#!/bin/sh
# Adds the settings window to the app launcher. Run it again if you move the project.
set -eu

project=$(cd "$(dirname "$0")/.." && pwd)
name=$(sed -n 's/^name = "\(.*\)"$/\1/p' "$project/src-tauri/Cargo.toml" | head -n 1)
program=$project/target/release/$name
if [ ! -x "$program" ]; then
  echo "Build the app first: $program is missing" >&2
  exit 1
fi

folder=${XDG_DATA_HOME:-$HOME/.local/share}/applications
mkdir -p "$folder"
cat > "$folder/$name.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name settings
Comment=Choose the microphone, output device and speech model
Exec="$program" settings
Icon=$project/src-tauri/icons/icon.png
StartupWMClass=$name
Categories=Settings;
Keywords=dictation;microphone;speech;voice;
ENTRY
echo "Added $folder/$name.desktop"
