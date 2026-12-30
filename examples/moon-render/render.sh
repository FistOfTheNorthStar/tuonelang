#!/bin/sh
# Compile the renderer with its maps and encode what it draws to out/moon.mp4.
# Any arguments go to the renderer: first frame, count, step, width, height,
# and samples per pixel edge (defaults: 0 780 1 1920 1080 3).
set -eu
cd "$(dirname "$0")"
tuo=${TUO:-tuo}
[ -f data/tint_map.tuo ] || ./fetch-maps.sh
mkdir -p out
"$tuo" build --release -o out/moon src/main.tuo data/height_map.tuo data/albedo_map.tuo data/tint_map.tuo
out/moon "$@" |
    ffmpeg -v error -y -f rawvideo -pixel_format rgb24 -video_size "${4:-1920}x${5:-1080}" -framerate 30 -i - \
        -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p \
        -c:v libx264 -preset slow -crf 15 -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
        -movflags +faststart out/moon.mp4
