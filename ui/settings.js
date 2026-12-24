const { invoke, Channel } = window.__TAURI__.core;

const $ = (id) => document.getElementById(id);
const TEST_HINT = "Records 3 seconds and plays them back. Nothing is saved.";
const SILENT = "No sound is coming in. The microphone may be muted.";

let view;
let silent = false;
let testing = false;
const drawn = {};

function hasChanged(part, data) {
  const json = JSON.stringify(data);
  if (drawn[part] === json) return false;
  drawn[part] = json;
  return true;
}

function element(tag, text, properties = {}) {
  return Object.assign(document.createElement(tag), { textContent: text, ...properties });
}

/** Sets text only when it differs, so screen readers don't repeat it. */
function say(id, text) {
  if ($(id).textContent !== text) $(id).textContent = text;
}

function drawPicker(id, picker) {
  if (hasChanged(id, picker)) {
    const names = picker.devices.map((device) => device.name);
    const options = picker.devices.map((device) => new Option(device.label, device.name));
    const automatic = picker.default ? `System default (${picker.default})` : "System default";
    options.unshift(new Option(automatic, ""));
    if (picker.chosen && !names.includes(picker.chosen.name)) {
      options.push(new Option(`${picker.chosen.label} (not connected)`, picker.chosen.name));
    }
    $(id).replaceChildren(...options);
    $(id).value = picker.chosen?.name ?? "";
  }
}

function drawNotes() {
  const { microphone, output } = view;
  const trouble = microphone.trouble ?? (silent ? SILENT : null);
  say("microphone-note", trouble ? sentence(trouble) : "On while this page is open, to show the level.");
  $("microphone-note").classList.toggle("trouble", Boolean(trouble));
  say("output-note", output.trouble ? sentence(output.trouble) : "Used for the sound test.");
  $("output-note").classList.toggle("trouble", Boolean(output.trouble));
  $("test").disabled = !testing && Boolean(microphone.trouble || output.trouble);

  const about = [microphone, output].map(({ chosen, default: automatic, trouble }) => [chosen, automatic, trouble]);
  if (hasChanged("test", [about, silent]) && !testing) tellTest(TEST_HINT, "Start test");
}

function tellTest(note, button, isTrouble = false) {
  say("test-note", note);
  $("test-note").classList.toggle("trouble", isTrouble);
  $("test").textContent = button;
  $("test").setAttribute("aria-disabled", testing);
}

function sentence(text) {
  return /[.?!]$/.test(text) ? text : `${text}.`;
}

function drawLevel(update) {
  const level = Math.round(update.level * 100);
  $("meter").firstElementChild.style.transform = `scaleX(${update.level})`;
  $("meter").setAttribute("aria-valuenow", level);
  if (silent !== update.silent) {
    silent = update.silent;
    drawNotes();
  }
}

function choose(id, command) {
  $(id).addEventListener("change", async () => {
    const device = view[id].devices.find((device) => device.name === $(id).value);
    const chosen = device ? { name: device.name, label: device.label } : null;
    try {
      await invoke(command, { device: chosen });
    } catch (error) {
      say(`${id}-note`, error);
    }
  });
}

async function test() {
  if (testing) return;
  testing = true;
  const chosen = () => JSON.stringify([view.microphone.chosen, view.output.chosen]);
  const before = chosen();
  try {
    tellTest("Say something now.", "Recording…");
    await invoke("record_test");
    tellTest("You should hear yourself now.", "Playing…");
    await invoke("play_test");
    testing = false;
    if (chosen() === before) tellTest("Done. If you didn't hear yourself, try another output device.", "Test again");
    else tellTest(TEST_HINT, "Start test");
  } catch (error) {
    testing = false;
    tellTest(sentence(error), "Test again", true);
  }
  drawNotes();
}

function size(bytes) {
  return bytes < 1e9 ? `${Math.round(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`;
}

function modelRow(model, busy) {
  const row = element("li", "");
  const words = model.live ? "Shows words while you speak." : "Can't show live words. They appear when you stop.";
  const about = model.bytes === null ? "File not found." : `${size(model.bytes)}. ${words}`;
  const text = element("div", "");
  text.append(element("h2", model.name), element("p", about, { className: "note" }));
  const actions = element("div", "", { className: "actions" });
  const isLoading = model.path === view.loading?.path;
  if (isLoading || model.inUse) {
    const state = element("span", isLoading ? "Loading…" : "In use", { className: "state", tabIndex: -1 });
    state.dataset.key = model.path;
    actions.append(state);
  } else {
    actions.append(
      modelButton(model.bytes === null ? "Try again" : "Use", model, busy, () => run("use_model", { path: model.path })),
      modelButton("Remove from list", model, false, () => run("remove_model", { path: model.path }), "btn quiet"),
    );
  }
  row.append(text, actions);
  return row;
}

function modelButton(label, model, busy, action, className = "btn") {
  const button = element("button", label, { type: "button", className });
  button.dataset.key = `${model.path} ${label}`;
  button.setAttribute("aria-label", `${label}: ${model.name}`);
  button.setAttribute("aria-disabled", busy);
  button.addEventListener("click", () => busy || action());
  return button;
}

function drawModels() {
  const busy = view.loading !== null;
  if (hasChanged("models", [view.models, view.loading])) {
    const focused = document.activeElement.dataset.key;
    const rows = view.models.map((model) => modelRow(model, busy));
    if (!rows.length && !busy) {
      rows.push(element("li", "No speech model yet. Add one to start dictating.", { className: "empty" }));
    }
    $("model-list").replaceChildren(...rows);
    if (focused) keepFocus(focused);
  }
  const isListed = view.models.some((model) => model.path === view.loading?.path);
  say("loading", busy && !isListed ? `Loading ${view.loading.name}…` : "");
  $("add").setAttribute("aria-disabled", busy);

  const { problem } = view;
  if (hasChanged("problem", problem)) {
    $("problem").hidden = !problem;
    if (problem) {
      const still = problem.stillUsing ? ` Still using ${problem.stillUsing}.` : "";
      $("problem").firstElementChild.textContent = `${problem.name} didn't load. ${problem.reason}${still}`;
      $("problem").scrollIntoView({ block: "nearest" });
    }
  }
}

/** Redrawing the list drops the focus. Go to the same item, or to what took its place. */
function keepFocus(key) {
  const items = [...document.querySelectorAll("[data-key]")];
  const next = items.find((item) => item.dataset.key === key)
    ?? items.find((item) => key.startsWith(`${item.dataset.key} `) || item.dataset.key.startsWith(`${key} `));
  (next ?? $("add")).focus();
}

async function run(command, details) {
  try {
    await invoke(command, details);
  } catch (error) {
    $("problem").hidden = false;
    $("problem").firstElementChild.textContent = error;
    $("problem").scrollIntoView({ block: "nearest" });
    delete drawn.problem;
  }
}

const NO_FILLER_MODEL = "Optional. A small model on this computer that removes “you know” and “I mean” when they add nothing. English only.";

function drawCleanup() {
  const { cleanup } = view;
  if (!hasChanged("cleanup", cleanup)) return;
  $("sounds").checked = cleanup.sounds;
  $("scratch").checked = cleanup.scratch;
  tellFillerModel();
  $("remove-filler").hidden = !cleanup.model;
}

function tellFillerModel() {
  const { model } = view.cleanup;
  tellFiller(model ? `Using ${model.split("/").pop()}.` : NO_FILLER_MODEL);
}

function tellFiller(note, isTrouble = false) {
  say("filler-note", note);
  $("filler-note").classList.toggle("trouble", isTrouble);
}

/** Runs a command of the Cleanup page and shows the page again if it fails. */
async function change(command, details) {
  tellFillerModel();
  try {
    await invoke(command, details);
  } catch (error) {
    delete drawn.cleanup;
    drawCleanup();
    tellFiller(error, true);
  }
}

function draw() {
  drawPicker("microphone", view.microphone);
  drawPicker("output", view.output);
  drawNotes();
  drawModels();
  drawCleanup();
}

function watch(page) {
  const updates = new Channel();
  updates.onmessage = (update) => {
    if (update.view) {
      view = update.view;
      draw();
    } else if (view) {
      drawLevel(update.level);
    }
  };
  invoke("watch", { page: updates, meter: page === "audio" });
}

const pages = [...document.querySelectorAll("nav button")];
function open(page) {
  for (const button of pages) {
    const current = button.dataset.page === page;
    button.toggleAttribute("aria-current", current);
    if (current) button.setAttribute("aria-current", "page");
    $(button.dataset.page).hidden = !current;
  }
  watch(page);
}

for (const button of pages) button.addEventListener("click", () => open(button.dataset.page));
choose("microphone", "choose_microphone");
choose("output", "choose_output");
$("test").addEventListener("click", test);
$("add").addEventListener("click", () => view.loading === null && run("add_model"));
$("sounds").addEventListener("change", () => change("remove_sounds", { on: $("sounds").checked }));
$("scratch").addEventListener("change", () => change("allow_scratch", { on: $("scratch").checked }));
$("add-filler").addEventListener("click", () => change("add_cleanup_model"));
$("remove-filler").addEventListener("click", () => {
  $("add-filler").focus();
  change("remove_cleanup_model");
});
$("hide-problem").addEventListener("click", () => {
  $("problem").hidden = true;
  $("add").focus();
  invoke("hide_problem");
});
open(location.search.slice(1));
