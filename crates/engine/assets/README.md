# Assets

## mannequin.bin

The player figure. It is baked from the Universal Animation Library
(Standard) by Quaternius: <https://quaternius.com>. Quaternius released it
under CC0 1.0 (public domain), so the baked file is committed here.

The baked file holds the "Mannequin" mesh and its 65-joint skeleton, scaled
to `AVATAR_HEIGHT`. It also holds five clips sampled at 30 Hz: Idle_Loop,
Walk_Loop, Jog_Fwd_Loop, Sprint_Loop, and Jump_Loop. `crates/engine/src/figure.rs`
describes the byte layout.

To rebuild it, run this command from the repository root. Use the
`Unreal-Godot` GLB files from the library's Standard download.

```sh
cargo run -p engine --example bake_mannequin -- \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard.glb" \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard_RM.glb" \
    crates/engine/assets/mannequin.bin
```

The in-place file supplies the mesh, the skeleton, and the poses. The
root-motion (`_RM`) file supplies the distance each locomotion loop
travels.
