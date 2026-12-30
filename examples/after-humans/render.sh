#!/bin/sh
# Compile the renderer and encode what it draws, with its soundtrack, to
# out/after-humans.mp4.
# Any arguments go to the renderer: first frame, count, step, width, height
# (defaults: 0 2444 1 1920 1080). The sound fits the full film only.
# Set MUSIC to an audio file to lay it over the film's own soundtrack.
set -eu
cd "$(dirname "$0")"
tuo=${TUO:-tuo}
mkdir -p out
"$tuo" build --release -o out/after-humans src/main.tuo
out/after-humans -1 > out/sound.pcm
if [ -n "${MUSIC:-}" ]; then
    # The music leads, the city stays audible under it, and both end together.
    ffmpeg -v error -y -f s16le -ar 44100 -ac 2 -i out/sound.pcm -i "$MUSIC" -filter_complex \
        "[1:a:0]aresample=44100,aformat=channel_layouts=stereo,volume=-3dB,afade=t=out:st=76:d=5.3[m];[0:a]volume=-7dB[s];[s][m]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.89:level=false" \
        -f s16le -ar 44100 -ac 2 out/mixed.pcm
    mv out/mixed.pcm out/sound.pcm
fi
out/after-humans "$@" |
    ffmpeg -v error -y \
        -f rawvideo -pixel_format rgb24 -video_size "${4:-1920}x${5:-1080}" -framerate 30 -i - \
        -f s16le -ar 44100 -ac 2 -i out/sound.pcm \
        -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p \
        -c:v libx264 -preset medium -crf 25 -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
        -c:a aac -b:a 160k -shortest -movflags +faststart out/after-humans.mp4
rm out/sound.pcm
