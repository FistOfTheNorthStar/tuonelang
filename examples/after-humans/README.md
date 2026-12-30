# after-humans

An 81-second film of a city in the five centuries after its people: the grid
fails, towers come down, the river takes the street, and one patrol drone keeps
its route until its light goes out. Every pixel and every sample comes from
tuonelang; there are no image, font or sound files.

    ./render.sh                          # out/after-humans.mp4, 1080p
    ./render.sh 0 2444 1 640 360         # the same film, small and quick
    MUSIC=track.mp3 ./render.sh          # with music over its own soundtrack

All need `tuo` on the `PATH` (or in `$TUO`) and `ffmpeg`, which only
compresses what the program writes.

## How a frame is made

- **Shapes** are filled by signed area: each edge adds the change in coverage
  it causes to the pixels it crosses, and a running sum along the row gives
  exact antialiasing.
- **Sprites** (facades new and ruined, trees, grass, clouds, stars) are drawn
  once at startup with the same fills and packed four channels to an `Int`.
  `par_map_with` lends them read-only to ten threads.
- **Light** is a scale and an offset per pixel: night darkens, a low sun warms,
  haze lifts far layers toward the sky's colour. It is applied as shapes are
  drawn, so the layers need no buffers of their own.
- **Time** is the only input. A frame is a pure function of the film clock, so
  threads draw frames in any order and pass a token round a ring of channels to
  write them in sequence.

The specs cover the clock, the light, the maps, fill coverage, pixel packing
and the lettering: `tuo test --manifest .`
