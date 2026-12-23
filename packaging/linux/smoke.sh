#!/usr/bin/env bash
# Open a document in the real program on a virtual screen, edit it and check the result.
# smoke.sh PROGRAM DOCUMENT PICTURE.png
set -euo pipefail
program=$1 document=$(realpath "$2") picture=$3
folder=$(mktemp -d)
export XDG_CONFIG_HOME=$folder/config XDG_STATE_HOME=$folder/state XDG_RUNTIME_DIR=$folder
export LIBGL_ALWAYS_SOFTWARE=1 WINIT_UNIX_BACKEND=x11
unset WAYLAND_DISPLAY
chmod 700 "$folder"
Xvfb -displayfd 3 -screen 0 1400x900x24 -nolisten tcp 3>"$folder/display" >/dev/null 2>&1 &
screen=$!
running=
finish() {
  if [ -n "$running" ]; then kill "$running" 2>/dev/null || true; fi
  kill "$screen" 2>/dev/null || true
}
trap finish EXIT
for _ in {1..100}; do [ -s "$folder/display" ] && break; sleep 0.1; done
DISPLAY=:$(cat "$folder/display")
export DISPLAY

shot() { import -window root "$1"; }
# How many pixels of the page differ between two pictures.
changed() { compare -metric AE -fuzz 10% "$1" "$2" null: 2>&1 | grep -oE '^[0-9]+' || true; }

"$program" "$document" >"$folder/log" 2>&1 &
running=$!
window=
for _ in {1..60}; do
  window=$(xdotool search --name "PDF Editor Offline" 2>/dev/null | tail -1) && [ -n "$window" ] && break
  sleep 0.5
done
if [ -z "$window" ]; then echo "No window appeared"; cat "$folder/log"; exit 1; fi
xdotool windowsize "$window" 1400 900
# A slow computer needs a moment before the new window accepts the keyboard.
for _ in {1..60}; do
  xdotool windowfocus "$window" 2>/dev/null && break
  sleep 0.5
done
sleep 8
shot "$folder/open.png"
# Turn the page with the command search, as a person would.
xdotool key ctrl+k; sleep 1
xdotool type --delay 60 "rotate page right"; sleep 1
xdotool key Return; sleep 6
shot "$picture"
kill -0 "$running" || { echo "The program ended"; cat "$folder/log"; exit 1; }
different=$(changed "$folder/open.png" "$picture")
echo "Changed pixels after turning the page: $different"
[ "${different:-0}" -gt 20000 ] || { echo "The page did not turn"; exit 1; }
