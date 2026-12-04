# Assets

The build embeds `elves.bin` if it is here, else `figures.bin`
(`crates/engine/build.rs` decides). `crates/engine/src/figure.rs` describes
the byte layout of both.

## elves.bin (not committed)

The player figures the game ships with: an elf man and an elf woman from
Quaternius's Characters - Fantasy Races Kit (Standard). Their licence, the
Quaternius Asset License, lets the game include them, but does not allow
redistributing the assets themselves. This repository is public, so the
baked file is gitignored. Bake it locally before you build a release.
`scripts/deploy-web.sh` refuses to deploy without it.

The bake puts each elf's body, hair, and eyes into one mesh over one
1024 x 1024 texture. The horns in the kit's files are left out. The
texture's alpha marks the underwear and the hair, which take the player's
colour.

`scripts/fetch-elves.sh` downloads both packs from itch.io (the free
Standard tiers), checks them against pinned hashes, caches them in
`target/quaternius`, and runs the bake. By hand, from the repository root,
with the two Quaternius downloads unzipped:

```sh
cargo run --release -p engine --example bake_figures -- \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard.glb" \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard_RM.glb" \
    "Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)/Elf_Male.glb" \
    "Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)/Elf_Female.glb" \
    crates/engine/assets/elves.bin
```

The in-place library file supplies the poses. The root-motion (`_RM`) file
supplies the distance each locomotion loop travels.

## figures.bin

The fallback when `elves.bin` is missing, so a fresh clone builds and its
tests run. All of it is the work of Quaternius (<https://quaternius.com>),
released under CC0 1.0 (public domain), so it is committed.

- **Clips.** Universal Animation Library (Standard): Idle_Loop, Walk_Loop,
  Jog_Fwd_Loop, Sprint_Loop, and Jump_Loop, sampled at 30 Hz.
- **Characters.** Two textured human bodies, a man and a woman, rigged to the
  library's 65-joint skeleton, with 512 x 512 skin textures and a dark suit.
  They were recovered from the GLBs embedded in the 2026-11-29 morning
  release build. The source files are lost, so this file cannot be baked
  again. It is format version 1, which has no dye mask: the suit is found by
  colour when the file loads.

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
vertex colours, baked shade, are kept per vertex. `crates/engine/src/model.rs`
describes the byte layout.

`scripts/fetch-nature.sh` downloads the GLBs from poly.pizza, checks them
against pinned hashes, and bakes them again (`examples/bake_props.rs`).
