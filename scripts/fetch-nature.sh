#!/usr/bin/env bash
# Downloads the models crates/art/assets/props.bin is baked from, checks
# them against pinned hashes, and runs the bake.
#
# They are from Quaternius's Stylized Nature MegaKit, released under CC0 1.0
# (public domain), as poly.pizza hosts them one model at a time
# (https://poly.pizza/bundle/Stylized-Nature-MegaKit-T34GZFA0fm).
# Being public domain, the baked props.bin is committed; this script is only
# needed to bake it again.
#
# Needs curl and shasum.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${LIGHTGLTS:-$HOME/lightglts}/quaternius-nature"
OUT="$ROOT/crates/art/assets/props.bin"

# file, poly.pizza id, sha256.
MODELS=(
  "tree1|2c5938cb-4005-4958-829b-e191be39b3b9|f38d3e28803609be98fc0fe2d3315f505ae2cd338168f12fec1f93299b4d39b6"
  "tree2|856b5db4-21c1-406b-a800-d96843d1ec69|2bbb3d68b88f9d05cddcc1d6d9cd1ec83c8652eda62bc26e973dee2b870415a9"
  "tree3|7bf2aa94-cc44-40d9-a93c-9489eb09e008|b591827c6aad32ec9fd964d878f3925c302d2a144597f1d5e84068df99b880ba"
  "pine1|3fc02c15-0e5e-4757-a553-2d065e3d0f44|4902bbecd22a9503871f48e5815f33dd7d51f4077299c16e0dd968217e46d435"
  "pine2|712aaefa-ae7f-4cb3-8834-a1b8860df3b2|b2cc7f2e672f94a41925ba831af8b3db9cbe6621172fb6f2717881c81c074e18"
  "bush2|af83abca-9b41-4229-9652-e336a5f5eaba|a7f0e022aa77a70a4681d4d435ddada1992b36f32c762cf6c3d0cab794dcf13a"
  "rock1|aaf0aaa7-c244-430a-908b-2ac57567d81c|c2ab966f16264b4e77de53b61a8a310028eb0a0a74ee40603dba7cf23ca3f322"
  "rock2|be5fef3a-4fa1-4d08-b2d4-82e02284588d|99881282aa8ee2bc89ac782911b90909c84e33d693c3a9c2ef5085f1d8214ffe"
  "rock3|73b7e249-300d-4d4b-9c31-a610b8a1ffec|65b04ecd64ef97ce53d2143d26aeb54c23609e7a98a6264d2ea561938cfd246e"
)

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

mkdir -p "$CACHE"
for model in "${MODELS[@]}"; do
  IFS='|' read -r name id want <<<"$model"
  glb="$CACHE/$name.glb"
  if [[ -f "$glb" && "$(sha256 "$glb")" == "$want" ]]; then
    echo "==> Have $name"
  else
    echo "==> Downloading $name"
    curl -fL --progress-bar -o "$glb.part" "https://static.poly.pizza/$id.glb"
    mv "$glb.part" "$glb"
    got="$(sha256 "$glb")"
    if [[ "$got" != "$want" ]]; then
      echo "error: $name has sha256 $got, expected $want" >&2
      exit 1
    fi
  fi
done

# In `art::Model::ALL` order. The plain bush is the flowering one
# without its flowers.
echo "==> Baking $OUT"
(cd "$ROOT" && cargo run --release -p art --example bake_props -- \
  "$CACHE/tree1.glb" "$CACHE/tree2.glb" "$CACHE/tree3.glb" \
  "$CACHE/pine1.glb" "$CACHE/pine2.glb" \
  "$CACHE/bush2.glb=bush!Flowers" "$CACHE/bush2.glb=flowerbush" \
  "$CACHE/rock1.glb" "$CACHE/rock2.glb" "$CACHE/rock3.glb" \
  "$OUT")
