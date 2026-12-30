# bloedpolder

A first-person shooter in a Dutch farming village that has joined a vampire
cult. Fight past the boers and milkmaids, find the Delft tile in the cheese
warehouse and the Gouda tile in the church, and end Count van der Zuig in his
mill.

![Fighting through the village](media/preview.webp)

    ./play.sh            # compile, then open http://localhost:1666
    ./play.sh 1667       # on another port
    MUSIC=track.mp3 ./play.sh   # your music instead of the organ, from now on

It needs `tuo` on the `PATH` (or in `$TUO`) and a browser.

| Input | Action |
|---|---|
| `W` `A` `S` `D`, `↑` `↓` | walk |
| mouse, `←` `→` | look |
| click, `Ctrl`, `X` | fire |
| `E`, `Space` | open doors |
| `1` `2` `3` | clog, garlic blunderbuss, stake mill |
| `M` | music |

The compass points to the next goal. The cult cannot cross water, so the canals
are safe, but the only way out of one is a jetty.

## How it works

Everything that makes the game is tuonelang; there are no image or sound files.
The page (`src/page.tuo`) only sends keys and shows and plays what comes back.

- **`world`** is the map. Each cell has a floor and a ceiling height, which is
  enough for canals, stepped gables, doors and a church.
- **`draw`** walks each screen column outward through the map, closing it in from
  below and above, so nothing is drawn twice. Ten threads share the scene through
  `par_map_with`.
- **`play`** is the rules. The state changes only in `step`, a sixtieth of a second
  at a time, so the same inputs always play the same game.
- **`art`** and **`sound`** paint and synthesise everything at startup, including
  the street organ's waltz.
- **`wire`** is HTTP and WebSocket, SHA-1 greeting included. It listens on loopback
  and lets only its own page play.
- **`pilot`** plays the game by itself:

      out/bloedpolder trial                # exits 0 if the pilot wins
      out/bloedpolder film 60 100 4        # its game as raw RGB, column by column

`./record.sh` makes a video of that game with its sound (it needs `ffmpeg`).

The dogfooding test runs the pilot on both backends and requires a win, the same
game and the same pictures.
