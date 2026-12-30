#!/bin/sh
# Download NASA's CGI Moon Kit maps (https://svs.gsfc.nasa.gov/4720) and turn
# them into the tuonelang modules src/main.tuo is compiled with. About 775 MB
# of downloads, kept in data/. ffmpeg only decodes and resizes here.
#
#   data/height_map.tuo  8192x4096  LOLA elevation, half-metres above 1727.4 km
#   data/albedo_map.tuo  8192x4096  LROC colour map, green channel, sRGB-encoded
#   data/tint_map.tuo    1024x512   the same map as RGB, for its hue only
set -eu
cd "$(dirname "$0")"
tuo=${TUO:-tuo}
mkdir -p data
base=https://assets.science.nasa.gov/content/dam/science/cds/svs/a000000/a004700/a004720
for f in lroc_color_16bit_srgb_8k.tif ldem_64_uint.tif; do
    [ -f "data/$f" ] || { curl -fL --retry 3 -o "data/$f.part" "$base/$f" && mv "data/$f.part" "data/$f"; }
done
ff="ffmpeg -v error -y"
$ff -i data/lroc_color_16bit_srgb_8k.tif -vf format=gbrp16le,extractplanes=g -f rawvideo data/albedo.le16
$ff -i data/lroc_color_16bit_srgb_8k.tif -vf scale=1024:512:flags=area,format=rgb48le -f rawvideo data/tint.le16
# The elevation TIFF is over ffmpeg's picture-size limit, but it is uncompressed
# with its pixels contiguous from byte 8: read it raw, as two 23040x5760 halves.
head -c 530841608 data/ldem_64_uint.tif | tail -c +9 |
    $ff -f rawvideo -pixel_format gray16le -video_size 23040x5760 -i - \
        -vf scale=8192:2048:flags=area,format=gray16le -f rawvideo data/height.le16
"$tuo" build --release -o data/pack tools/pack.tuo
data/pack
rm data/height.le16 data/albedo.le16 data/tint.le16
ls -l data
