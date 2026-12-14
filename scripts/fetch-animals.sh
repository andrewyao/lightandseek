#!/usr/bin/env bash
# Downloads the four animals crates/art/assets/beasts.bin is baked from,
# checks them against pinned hashes, and runs the bake.
#
# They are from Quaternius's Ultimate Animated Animal Pack, released under
# CC0 1.0 (public domain; https://quaternius.com/packs/ultimateanimatedanimals.html),
# as poly.pizza hosts them one model at a time under
# https://poly.pizza/u/Quaternius (the pack's own Google Drive folder often
# refuses downloads over quota).
# Being public domain, the baked beasts.bin is committed; this script is
# only needed to bake it again.
#
# Needs curl and shasum.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${LIGHTGLTS:-$HOME/lightglts}/quaternius-animals"
OUT="$ROOT/crates/art/assets/beasts.bin"

# name, poly.pizza file, sha256, metres tall once baked.
ANIMALS=(
  "Deer|4b6c2a41-43c7-404c-ae37-e8c4645ff93b|fabf360b22eaccccd056ee99d698a9562d15aa245821f96e4fbad6db3751604e|1.35"
  "Stag|a9c69fbc-bf7c-4585-9a49-a82e0be1ac6b|3c2df7c13a3d37c8660684e46aa1e5a2bf7e91a9b279983921d48bd93d0b67ed|1.6"
  "Fox|e18e86df-1692-48d8-ac6e-1e25ab4ad574|9917771e1414c46557b011cbaaee6de82a827605008227a364c3862f0be62ddc|0.6"
  "Wolf|f1d12388-e39b-4157-b32a-646a1d089fc4|16ac96339d06f7def9af20d5d9b27622d61e53580dab43970c9edb1bffbe8f84|0.95"
)

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

mkdir -p "$CACHE"
specs=()
for animal in "${ANIMALS[@]}"; do
  IFS='|' read -r name file want tall <<<"$animal"
  glb="$CACHE/$name.glb"
  if [[ -f "$glb" && "$(sha256 "$glb")" == "$want" ]]; then
    echo "==> Have $name"
  else
    echo "==> Downloading $name"
    curl -fL --progress-bar -o "$glb.part" "https://static.poly.pizza/$file.glb"
    mv "$glb.part" "$glb"
    got="$(sha256 "$glb")"
    if [[ "$got" != "$want" ]]; then
      echo "error: $name has sha256 $got, expected $want" >&2
      exit 1
    fi
  fi
  specs+=("$glb=$tall")
done

echo "==> Baking $OUT"
(cd "$ROOT" && cargo run --release -p art --example bake_figures -- --beasts "${specs[@]}" "$OUT")
