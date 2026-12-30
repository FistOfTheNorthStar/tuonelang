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
- **`tools/pack.tuo`** turns the maps into tuonelang source.
- **ffmpeg** decodes NASA's TIFFs and compresses the finished frames.

The surface is measured, not invented: [LOLA elevation and the LROC colour
map](https://svs.gsfc.nasa.gov/4720) (NASA's Scientific Visualization Studio),
both at 8192x4096, 1.3 km to the texel at the equator. Relief is true scale.
The stars are random, and the exposure follows the shot, so brightness is not
comparable between frames.

## Two things v0 shaped

**The maps are string literals.** `std::rt::par_map` hands a worker one `Int`,
so threads cannot share an array that one of them loaded, and ten copies of
the maps would be 2 GB. A `Str` literal is static data every thread can see.
The compiler takes the 200 MB of generated source in about two seconds.

**Frames are ordered by a ring of channels.** Each of ten threads renders every
tenth frame, and a token passed from channel to channel lets them write in
turn.

This is not a package the dogfooding tests run: it needs the downloaded maps.
The specs cover the mathematics and run with `tuo spec` once the maps exist.
