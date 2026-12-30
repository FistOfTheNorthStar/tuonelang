#!/bin/sh
# Film the pilot's whole game, with sound, to out/bloedpolder.mp4. Uses the
# music play.sh was given, or the organ. An argument is the number of ticks
# (sixtieths of a second) to film.
set -eu
cd "$(dirname "$0")"
tuo=${TUO:-tuo}
ticks=${1:-10080}
mkdir -p out
"$tuo" build --release --manifest . -o out/film
if [ -f out/music.mp3 ]; then
    out/film noise "$ticks" 0 > out/noise.pcm
    set -- -stream_loop -1 -i out/music.mp3 -filter_complex \
        "[2:a]aresample=44100,volume=0.3[m];[1:a]aresample=44100[e];[e][m]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.95:level=false[a]"
else
    out/film noise "$ticks" 1 > out/noise.pcm
    set -- -filter_complex "[1:a]aresample=44100[a]"
fi
# Frames arrive a column at a time, so they are transposed; the pixels stay square.
out/film film 1 "$ticks" 1 |
    ffmpeg -v error -y \
        -f rawvideo -pixel_format rgb24 -video_size 270x480 -framerate 60 -i - \
        -f s16le -ar 22050 -ac 2 -i out/noise.pcm "$@" \
        -map 0:v -map "[a]" \
        -vf "transpose=0,scale=1920:1080:flags=neighbor:out_color_matrix=bt709:out_range=tv,format=yuv420p" \
        -c:v libx264 -preset veryfast -crf 21 -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
        -c:a aac -b:a 192k -shortest -movflags +faststart out/bloedpolder.mp4
rm out/noise.pcm out/film
