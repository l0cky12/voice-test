#!/usr/bin/env bash
# Puts the speech engine in engine/, with the change in patches/ that gets the
# text ready before the user stops. Cargo needs it there before it can build.
set -euo pipefail

version=0.6.0
declare -A sums=(
  [transcribe-cpp]=ed958c9cb5e615db6d234747d45c02d20dafd7f61a67a89fde9c4cba4523ebba
  [transcribe-cpp-sys]=7f20aca77f01e07a7080ee850286b03518e65514b7478348287d2c7a7c69473e
)
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
change=patches/transcribe-cpp-preview.patch
made_from=$(cat "$change" "scripts/${BASH_SOURCE[0]##*/}" | sha256sum)
if [[ $(cat engine/made-from 2>/dev/null) == "$made_from" ]]; then
  echo "engine/ is ready"
  exit
fi

new=$(mktemp -d engine.XXXXXX)
trap 'rm -rf "$new"' EXIT
for crate in "${!sums[@]}"; do
  file=$new/$crate.crate
  curl -fsSL -o "$file" "https://static.crates.io/crates/$crate/$crate-$version.crate"
  echo "${sums[$crate]}  $file" | sha256sum --check --quiet
  tar -xzf "$file" -C "$new"
  mv "$new/$crate-$version" "$new/$crate"
  rm "$file"
done
patch --quiet -d "$new" -p1 <"$change"
echo "$made_from" >"$new/made-from"
rm -rf engine
mv "$new" engine
trap - EXIT
echo "engine/ is ready"
