//! Lists, records from and plays to audio devices, on one PipeWire thread.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use pipewire::{
    channel::{self, Receiver, Sender},
    context::ContextRc,
    core::{self, CoreRc, PW_ID_CORE},
    main_loop::MainLoopRc,
    metadata::{Metadata, MetadataListener},
    node::{Node, NodeListener},
    properties::properties,
    registry::{self, GlobalObject, RegistryRc},
    spa::{
        self,
        param::{
            ParamType,
            audio::{AudioFormat, AudioInfoRaw},
        },
        pod::{
            Object, Pod, Value, ValueArray, deserialize::PodDeserializer, serialize::PodSerializer,
        },
        utils::{Direction, SpaTypes, dict::DictRef},
    },
    stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState},
    types::ObjectType,
};
use serde::Serialize;

use crate::{
    NAME,
    changes::Changes,
    settings::ChosenDevice,
    speech::{RATE, Sound},
};

const RETRY_TIME: Duration = Duration::from_secs(1);
const SAMPLE_SIZE: usize = size_of::<f32>();
const NO_PIPEWIRE: &str = "The sound system (PipeWire) isn't running";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Device {
    pub name: String,
    pub label: String,
    /// Muted, or turned down to nothing.
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub running: bool,
    pub microphones: Vec<Device>,
    pub outputs: Vec<Device>,
    pub default_microphone: Option<String>,
    pub default_output: Option<String>,
}

impl Devices {
    /// The microphone to record from, or why there's none. A chosen one is
    /// never swapped for another without the user knowing.
    pub fn microphone(&self, chosen: Option<&ChosenDevice>) -> Result<&Device, String> {
        let default = self.default_microphone.as_ref();
        self.pick(&self.microphones, chosen, default, "No microphone found")
    }

    pub fn output(&self, chosen: Option<&ChosenDevice>) -> Result<&Device, String> {
        let default = self.default_output.as_ref();
        self.pick(&self.outputs, chosen, default, "No output device found")
    }

    fn pick<'a>(
        &self,
        devices: &'a [Device],
        chosen: Option<&ChosenDevice>,
        default: Option<&String>,
        none: &str,
    ) -> Result<&'a Device, String> {
        if !self.running {
            return Err(NO_PIPEWIRE.into());
        }
        let name = chosen.map(|device| &device.name).or(default);
        let found = devices.iter().find(|device| Some(&device.name) == name);
        match (found, chosen) {
            (Some(device), _) if device.muted => Err(format!("{} is muted", device.label)),
            (Some(device), _) => Ok(device),
            (None, Some(device)) => Err(format!("{} isn't connected", device.label)),
            (None, None) => Err(none.into()),
        }
    }
}

enum Command {
    Connect,
    Record(u32, String, mpsc::Sender<Sound>),
    Play(u32, String, Vec<f32>, mpsc::Sender<Result<(), String>>),
    End(u32),
}

pub struct Audio {
    commands: Sender<Command>,
    devices: Arc<Mutex<Devices>>,
    streams: AtomicU32,
}

/// An open microphone. Dropping it closes the microphone and the channel.
pub struct Recording {
    stream: u32,
    commands: Sender<Command>,
    _keeps_channel_open: mpsc::Sender<Sound>,
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::End(self.stream));
    }
}

impl Audio {
    pub fn start(changes: Changes) -> Self {
        let (commands, receiver) = channel::channel();
        let devices = Arc::new(Mutex::new(Devices::default()));
        let thread = PipeWire {
            commands: commands.clone(),
            devices: devices.clone(),
            changes,
        };
        thread::spawn(move || {
            if let Err(error) = thread.run(receiver) {
                eprintln!("{NAME}: audio: {error}");
            }
        });
        Self {
            commands,
            devices,
            streams: AtomicU32::new(0),
        }
    }

    pub fn devices(&self) -> Devices {
        lock(&self.devices).clone()
    }

    /// Records from the device with this name until the recording is dropped.
    pub fn record(&self, device: &str) -> (Recording, mpsc::Receiver<Sound>) {
        let (sounds, receiver) = mpsc::channel();
        let stream = self.next_stream();
        self.send(Command::Record(stream, device.into(), sounds.clone()));
        let recording = Recording {
            stream,
            commands: self.commands.clone(),
            _keeps_channel_open: sounds,
        };
        (recording, receiver)
    }

    /// Plays to the device with this name and waits until it has been heard.
    pub fn play(&self, device: &str, samples: Vec<f32>) -> Result<(), String> {
        let length = Duration::from_secs_f64(samples.len() as f64 / f64::from(RATE));
        let (done, result) = mpsc::channel();
        let stream = self.next_stream();
        self.send(Command::Play(stream, device.into(), samples, done));
        let result = result.recv_timeout(length + Duration::from_secs(3));
        self.send(Command::End(stream));
        result.unwrap_or_else(|_| Err("The output device didn't play the sound".into()))
    }

    fn next_stream(&self) -> u32 {
        self.streams.fetch_add(1, Ordering::Relaxed)
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

fn lock(devices: &Mutex<Devices>) -> MutexGuard<'_, Devices> {
    devices.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread that talks to PipeWire. Its callbacks send commands instead of
/// dropping the object that called them.
#[derive(Clone)]
struct PipeWire {
    commands: Sender<Command>,
    devices: Arc<Mutex<Devices>>,
    changes: Changes,
}

type OpenStream = (Box<dyn std::any::Any>, StreamRc);

/// Everything that ends when PipeWire restarts. Listeners come first, so they
/// are dropped before what they listen to.
struct Connection {
    streams: BTreeMap<u32, OpenStream>,
    _listeners: (registry::Listener, core::Listener),
    _registry: RegistryRc,
    core: CoreRc,
}

fn add_stream(
    connection: &mut Option<Connection>,
    id: u32,
    open: impl FnOnce(&CoreRc) -> Result<OpenStream, pipewire::Error>,
) -> Result<(), String> {
    let connection = connection.as_mut().ok_or(NO_PIPEWIRE)?;
    let stream = open(&connection.core).map_err(|error| error.to_string())?;
    connection.streams.insert(id, stream);
    Ok(())
}

#[derive(Default)]
struct Globals {
    nodes: BTreeMap<u32, KnownNode>,
    defaults: Option<(MetadataListener, Metadata)>,
}

struct KnownNode {
    _listener: NodeListener,
    _node: Node,
    kind: Kind,
    device: Device,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Microphone,
    Output,
}

impl PipeWire {
    fn run(self, commands: Receiver<Command>) -> Result<(), pipewire::Error> {
        pipewire::init();
        let main_loop = MainLoopRc::new(None)?;
        let context = ContextRc::new(&main_loop, None)?;
        let connection = RefCell::new(None);
        self.send(Command::Connect);
        let _attached = commands.attach(main_loop.loop_(), move |command| {
            let mut connection = connection.borrow_mut();
            self.obey(command, &context, &mut connection);
        });
        main_loop.run();
        Ok(())
    }

    fn obey(&self, command: Command, context: &ContextRc, connection: &mut Option<Connection>) {
        match command {
            Command::Connect => {
                *connection = None;
                *connection = self.connect(context).ok();
                self.set_devices(|devices| {
                    *devices = Devices {
                        running: connection.is_some(),
                        ..Devices::default()
                    }
                });
                if connection.is_none() {
                    self.connect_later();
                }
            }
            Command::End(stream) => {
                if let Some(connection) = connection {
                    connection.streams.remove(&stream);
                }
            }
            Command::Record(stream, device, sounds) => {
                let lost = sounds.clone();
                let opened = add_stream(connection, stream, |core| {
                    self.record(core, stream, &device, sounds)
                });
                if let Err(reason) = opened {
                    let _ = lost.send(Sound::Lost(reason));
                }
            }
            Command::Play(stream, device, samples, done) => {
                let failed = done.clone();
                let opened = add_stream(connection, stream, |core| {
                    self.play(core, stream, &device, samples, done)
                });
                if let Err(reason) = opened {
                    let _ = failed.send(Err(reason));
                }
            }
        }
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    fn connect_later(&self) {
        let commands = self.commands.clone();
        thread::spawn(move || {
            thread::sleep(RETRY_TIME);
            let _ = commands.send(Command::Connect);
        });
    }

    fn set_devices(&self, change: impl FnOnce(&mut Devices)) {
        let mut devices = lock(&self.devices);
        let before = devices.clone();
        change(&mut devices);
        let changed = *devices != before;
        drop(devices);
        if changed {
            self.changes.notify();
        }
    }

    fn connect(&self, context: &ContextRc) -> Result<Connection, pipewire::Error> {
        let core = context.connect_rc(None)?;
        let this = self.clone();
        let core_listener = core
            .add_listener_local()
            .error(move |id, _, _, _| {
                if id == PW_ID_CORE {
                    this.set_devices(|devices| *devices = Devices::default());
                    this.connect_later();
                }
            })
            .register();

        let registry = core.get_registry_rc()?;
        let globals = Rc::new(RefCell::new(Globals::default()));
        let (added, removed) = (self.clone(), self.clone());
        let (globals_added, weak_registry) = (globals.clone(), registry.downgrade());
        let registry_listener = registry
            .add_listener_local()
            .global(move |global| {
                if let Some(registry) = weak_registry.upgrade() {
                    added.add_global(&registry, &globals_added, global);
                }
            })
            .global_remove(move |id| {
                if globals.borrow_mut().nodes.remove(&id).is_some() {
                    removed.list_devices(&globals.borrow());
                }
            })
            .register();
        Ok(Connection {
            streams: BTreeMap::new(),
            _listeners: (registry_listener, core_listener),
            _registry: registry,
            core,
        })
    }

    fn add_global(
        &self,
        registry: &RegistryRc,
        globals: &Rc<RefCell<Globals>>,
        global: &GlobalObject<&DictRef>,
    ) {
        let Some(props) = global.props else { return };
        if global.type_ == ObjectType::Metadata && props.get("metadata.name") == Some("default") {
            let Ok(metadata) = registry.bind::<Metadata, _>(global) else {
                return;
            };
            let this = self.clone();
            let listener = metadata
                .add_listener_local()
                .property(move |_, key, _, value| {
                    this.set_default(key, value);
                    0
                })
                .register();
            globals.borrow_mut().defaults = Some((listener, metadata));
        }
        if global.type_ != ObjectType::Node {
            return;
        }
        let kind = match props.get("media.class") {
            Some("Audio/Source" | "Audio/Source/Virtual") => Kind::Microphone,
            Some("Audio/Sink") => Kind::Output,
            _ => return,
        };
        let Some(name) = props.get("node.name") else {
            return;
        };
        let Ok(node) = registry.bind::<Node, _>(global) else {
            return;
        };
        let (this, id, weak) = (self.clone(), global.id, Rc::downgrade(globals));
        let listener = node
            .add_listener_local()
            .param(move |_, _, _, _, param| {
                let (Some(globals), Some(muted)) = (weak.upgrade(), param.and_then(is_muted))
                else {
                    return;
                };
                if let Some(known) = globals.borrow_mut().nodes.get_mut(&id) {
                    known.device.muted = muted;
                }
                this.list_devices(&globals.borrow());
            })
            .register();
        node.subscribe_params(&[ParamType::Props]);
        let label = props.get("node.description").or(props.get("node.nick"));
        let known = KnownNode {
            _listener: listener,
            _node: node,
            kind,
            device: Device {
                name: name.into(),
                label: label.unwrap_or(name).into(),
                muted: false,
            },
        };
        globals.borrow_mut().nodes.insert(id, known);
        self.list_devices(&globals.borrow());
    }

    fn list_devices(&self, globals: &Globals) {
        let list = |kind| {
            let nodes = globals.nodes.values().filter(|node| node.kind == kind);
            let mut devices: Vec<Device> = nodes.map(|node| node.device.clone()).collect();
            devices.sort_by_cached_key(|device| (device.label.to_lowercase(), device.name.clone()));
            devices
        };
        self.set_devices(|devices| {
            devices.microphones = list(Kind::Microphone);
            devices.outputs = list(Kind::Output);
        });
    }

    fn set_default(&self, key: Option<&str>, value: Option<&str>) {
        let name = value
            .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
            .and_then(|value| Some(value.get("name")?.as_str()?.to_owned()));
        self.set_devices(|devices| match key {
            Some("default.audio.source") => devices.default_microphone = name,
            Some("default.audio.sink") => devices.default_output = name,
            _ => {}
        });
    }

    fn record(
        &self,
        core: &CoreRc,
        id: u32,
        device: &str,
        sounds: mpsc::Sender<Sound>,
    ) -> Result<OpenStream, pipewire::Error> {
        let this = self.clone();
        let stream = open_stream(core, "Capture", device)?;
        let listener: StreamListener<_> = stream
            .add_local_listener_with_user_data(sounds)
            .state_changed(move |_, sounds, _, state| {
                if has_ended(&state) {
                    let _ = sounds.send(Sound::Lost("The microphone was unplugged".into()));
                    this.send(Command::End(id));
                }
            })
            .process(|stream, sounds| {
                while let Some(mut buffer) = stream.dequeue_buffer() {
                    let Some(data) = buffer.datas_mut().first_mut() else {
                        continue;
                    };
                    let start = data.chunk().offset() as usize;
                    let end = start + data.chunk().size() as usize;
                    let Some(bytes) = data.data().and_then(|data| data.get(start..end)) else {
                        continue;
                    };
                    let samples = bytes.as_chunks::<SAMPLE_SIZE>().0;
                    let samples = samples.iter().map(|bytes| f32::from_le_bytes(*bytes));
                    let _ = sounds.send(Sound::Samples(samples.collect()));
                }
            })
            .register()?;
        connect_stream(&stream, Direction::Input)?;
        Ok((Box::new(listener), stream))
    }

    fn play(
        &self,
        core: &CoreRc,
        id: u32,
        device: &str,
        samples: Vec<f32>,
        done: mpsc::Sender<Result<(), String>>,
    ) -> Result<OpenStream, pipewire::Error> {
        let this = self.clone();
        let drained = done.clone();
        let stream = open_stream(core, "Playback", device)?;
        let listener = stream
            .add_local_listener_with_user_data(samples.into_iter())
            .state_changed(move |_, _, _, state| {
                if has_ended(&state) {
                    let _ = done.send(Err("The output device was unplugged".into()));
                    this.send(Command::End(id));
                }
            })
            .process(|stream, samples| {
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let Some(data) = buffer.datas_mut().first_mut() else {
                    return;
                };
                let mut size = 0;
                if let Some(bytes) = data.data() {
                    let room = bytes.as_chunks_mut::<SAMPLE_SIZE>().0;
                    for (space, sample) in room.iter_mut().zip(samples.by_ref()) {
                        *space = sample.to_le_bytes();
                        size += SAMPLE_SIZE;
                    }
                }
                let chunk = data.chunk_mut();
                *chunk.offset_mut() = 0;
                *chunk.stride_mut() = SAMPLE_SIZE as i32;
                *chunk.size_mut() = size as u32;
                drop(buffer);
                if samples.len() == 0 {
                    let _ = stream.flush(true);
                }
            })
            .drained(move |_, _| {
                let _ = drained.send(Ok(()));
            })
            .register()?;
        connect_stream(&stream, Direction::Output)?;
        Ok((Box::new(listener), stream))
    }
}

/// A stream that stays on its device. Without these properties PipeWire would
/// move it to another one when the device is missing or unplugged.
fn open_stream(core: &CoreRc, category: &str, device: &str) -> Result<StreamRc, pipewire::Error> {
    let properties = properties! {
        "media.type" => "Audio",
        "media.category" => category,
        "node.name" => NAME,
        "application.name" => NAME,
        "target.object" => device,
        "node.dont-reconnect" => "true",
        "node.dont-fallback" => "true",
        "state.restore-target" => "false",
    };
    StreamRc::new(core.clone(), NAME, properties)
}

fn has_ended(state: &StreamState) -> bool {
    matches!(state, StreamState::Error(_) | StreamState::Unconnected)
}

/// Connects a stream of mono sound at the rate the speech models take.
/// PipeWire converts it to and from what the device uses.
fn connect_stream(stream: &Stream, direction: Direction) -> Result<(), pipewire::Error> {
    let mut format = AudioInfoRaw::new();
    format.set_format(AudioFormat::F32LE);
    format.set_rate(RATE);
    format.set_channels(1);
    let format = Value::Object(Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: format.into(),
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    PodSerializer::serialize(&mut bytes, &format).map_err(|_| pipewire::Error::CreationFailed)?;
    let pod = Pod::from_bytes(bytes.get_ref()).ok_or(pipewire::Error::CreationFailed)?;
    let flags = StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS;
    stream.connect(direction, None, flags, &mut [pod])
}

fn is_muted(param: &Pod) -> Option<bool> {
    let (_, value) = PodDeserializer::deserialize_any_from(param.as_bytes()).ok()?;
    let Value::Object(props) = value else {
        return None;
    };
    let property = |key| {
        let found = props.properties.iter().find(|property| property.key == key);
        found.map(|property| &property.value)
    };
    let is_on = |key| matches!(property(key), Some(Value::Bool(true)));
    let volumes = property(spa::sys::SPA_PROP_channelVolumes);
    let silent = matches!(volumes, Some(Value::ValueArray(ValueArray::Float(volumes)))
        if !volumes.is_empty() && volumes.iter().all(|volume| *volume == 0.0));
    let known = property(spa::sys::SPA_PROP_mute).is_some() || volumes.is_some();
    known.then(|| is_on(spa::sys::SPA_PROP_mute) || is_on(spa::sys::SPA_PROP_softMute) || silent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, muted: bool) -> Device {
        Device {
            name: name.into(),
            label: format!("The {name}"),
            muted,
        }
    }

    fn chosen(name: &str) -> ChosenDevice {
        ChosenDevice {
            name: name.into(),
            label: format!("The {name}"),
        }
    }

    #[test]
    fn a_missing_choice_is_never_swapped_for_the_default() {
        let devices = Devices {
            running: true,
            microphones: vec![device("desk", false), device("webcam", true)],
            default_microphone: Some("desk".into()),
            ..Devices::default()
        };
        assert_eq!(devices.microphone(None).unwrap().name, "desk");
        let gone = devices.microphone(Some(&chosen("headset")));
        assert_eq!(gone.unwrap_err(), "The headset isn't connected");
        let muted = devices.microphone(Some(&chosen("webcam")));
        assert_eq!(muted.unwrap_err(), "The webcam is muted");
        assert_eq!(devices.output(None).unwrap_err(), "No output device found");
        assert!(
            Devices::default()
                .microphone(None)
                .unwrap_err()
                .contains("PipeWire")
        );
    }
}
