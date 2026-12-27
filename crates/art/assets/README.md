# Assets

lightrender's `src/figure.rs` and `src/model.rs` describe the byte layouts.

## figures.bin

The players: a boy and a girl of about six. All of it is made from the work
of Quaternius (<https://quaternius.com>), released under CC0 1.0 (public
domain), so it is committed.

- **Clips.** Universal Animation Library (Standard): Idle_Loop, Walk_Loop,
  Jog_Fwd_Loop, Sprint_Loop, and Jump_Loop, sampled at 30 Hz.
- **Characters.** Universal Base Characters (Standard): the two bodies and
  their hairstyles, on the library's 65-joint skeleton. The bake
  (`examples/bake_figures/child.rs`) gives them a child's proportions: a
  bigger head, shorter limbs, and one flat, straight trunk for both. It
  refuses a chest that is not flat. Clothes are painted per part, so every
  player is dressed.

`scripts/fetch-figures.sh` downloads both packs from itch.io, checks them
against pinned hashes, caches them in `~/lightglts/quaternius`, and bakes
them again.

## beasts.bin

The animals hiders become in the forest: a deer, a stag, a fox, and a
wolf, from Quaternius's Ultimate Animated Animal Pack
(<https://quaternius.com/packs/ultimateanimatedanimals.html>), released
under CC0 1.0 (public domain), so it is committed. Each animal keeps its
own skeleton and plays its own Idle, Walk, Gallop, and Gallop_Jump clips.
Each material's flat colour becomes one cell of a small palette texture,
with no dye mask. The bake turns each to face +Z with its feet on the
ground and scales it to a set height. It measures how far each loop
travels by how fast a planted hoof slides back.

`scripts/fetch-animals.sh` downloads the four GLBs from poly.pizza, checks
them against pinned hashes, and bakes them again.

## props.bin

The scenery models: three broadleaf trees, two pines, a bush with and
without flowers, and three rocks, from Quaternius's Stylized Nature MegaKit
(<https://poly.pizza/bundle/Stylized-Nature-MegaKit-T34GZFA0fm>), released
under CC0 1.0 (public domain), so it is committed. Each model keeps its own
mesh in metres; every base colour texture becomes one 512 x 512 layer of a
shared texture array, its alpha cutting the leaves out. The models' grey
vertex colours, baked shade, are kept per vertex. lightrender's `src/model.rs`
describes the byte layout.

`scripts/fetch-nature.sh` downloads the GLBs from poly.pizza, checks them
against pinned hashes, and bakes them again (`examples/bake_props.rs`).

## sydney.bin (not here)

Sydney's ground and skyline, and one Opera House shell, come from the
`cityart` crate in the lightglts repository. The web build writes them to
`assets/sydney.bin` (`examples/web_assets.rs`). They are drawn from map data
[© OpenStreetMap contributors](https://www.openstreetmap.org/copyright),
under the ODbL, which the game credits on screen wherever Sydney is chosen or
played.

## fir.bin

The living room's Christmas tree and its far twin, grown and painted by
lightandxmas's baker with no downloads. The fir is about 2,300 triangles and
its far twin about 480. To bake it again, run in the lightandxmas repository

```sh
cargo run --release -p art --example bake_props -- @fir-0 @fir-0-far fir.bin
```
