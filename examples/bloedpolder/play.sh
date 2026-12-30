#!/bin/sh
# Compile the game and open it in the browser. An argument is the port to use.
# Set MUSIC to an MP3 file to have it, from then on, in place of the organ.
set -eu
cd "$(dirname "$0")"
tuo=${TUO:-tuo}
port=${1:-1666}
mkdir -p out
"$tuo" build --release --manifest . -o out/bloedpolder.new
mv out/bloedpolder.new out/bloedpolder
if [ -n "${MUSIC:-}" ]; then cp "$MUSIC" out/music.mp3; fi
if command -v open >/dev/null; then look=open; else look=xdg-open; fi
(sleep 1; "$look" "http://localhost:$port") &
exec out/bloedpolder "$port" out/music.mp3
