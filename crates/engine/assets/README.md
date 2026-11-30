# Assets

## figures.bin

The player figures. All of it is the work of Quaternius
(<https://quaternius.com>), released under CC0 1.0 (public domain), so the
baked file is committed here.

- **Clips.** Universal Animation Library (Standard): Idle_Loop, Walk_Loop,
  Jog_Fwd_Loop, Sprint_Loop, and Jump_Loop, sampled at 30 Hz.
- **Characters.** Two textured human bodies, a man and a woman, rigged to the
  library's 65-joint skeleton. Each has a 512 x 512 PNG skin texture with a
  dark suit, which the game dyes in the player's colour. The source files
  for these were lost. They were recovered from the GLBs embedded in the
  2026-11-29 morning release build, whose generator string reads
  "lightandseek bake (Quaternius CC0)".

`crates/engine/src/figure.rs` describes the byte layout.

To rebuild the file, run this command from the repository root. Use the
`Unreal-Godot` GLB files from the library's Standard download, then the
recovered man and woman, in that order.

```sh
cargo run -p engine --example bake_figures -- \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard.glb" \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard_RM.glb" \
    recovered_3789655.glb recovered_4819621.glb \
    crates/engine/assets/figures.bin
```

The in-place library file supplies the poses. The root-motion (`_RM`) file
supplies the distance each locomotion loop travels. Each character file
supplies a mesh, its rest pose and bind, and its texture.
