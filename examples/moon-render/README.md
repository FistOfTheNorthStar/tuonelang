# moon-render

A 26-second 1080p film of the Moon, ray traced in tuonelang: a lunation seen
from the Earth's direction, then a descent to the terminator and a low pass
north from Tycho.

    ./render.sh                         # out/moon.mp4
    ./render.sh 0 780 1 640 360 2       # the same shot, small and quick

The full render takes roughly a quarter of an hour on ten cores. Both
commands need `tuo` on the `PATH` (or in `$TUO`) and `ffmpeg`. The first run
calls `fetch-maps.sh`, which downloads about 775 MB from NASA.

## What does what

- **`src/main.tuo`** computes every pixel: the camera path, the ray-terrain
  intersection, the lunar-Lambert reflectance, shadows marched toward a Sun
  with a real angular size, earthshine, stars, and the tone curve. It writes
  raw RGB frames to standard output.
- **ffmpeg** decodes NASA's TIFFs and compresses the finished frames.

The surface is measured, not invented: [LOLA elevation and the LROC colour
map](https://svs.gsfc.nasa.gov/4720) (NASA's Scientific Visualization Studio),
both at 8192x4096, 1.3 km to the texel at the equator. Relief is true scale.
The stars are random, and the exposure follows the shot, so brightness is not
comparable between frames.

## How the threads share

`main` loads the maps once, 137 MB of them, and lends them to ten threads
through `std::sync::par_map_with`. The threads can read them and nothing can
write them, so there is nothing to lock.

Each thread renders every tenth frame. A token passed around a ring of channels
lets them write in order.

The specs cover the mathematics and need no maps: `tuo test --manifest .`
