#!/usr/bin/env bash
# Downloads the two free Quaternius packs that crates/art/assets/figures.bin
# is baked from, checks them against pinned hashes, and runs the bake.
#
# Both packs are CC0 1.0 (public domain), so the baked figures.bin is
# committed and this script only needs running to change the figures.
# The packs are "name your own price" on itch.io; this takes the free
# "No thanks, just take me to the downloads" path, the same requests the
# page's own buttons make. The zips are cached in ~/lightglts/quaternius.
#
# Needs curl, unzip, and shasum.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CACHE="${LIGHTGLTS:-$HOME/lightglts}/quaternius"
OUT="$ROOT/crates/art/assets/figures.bin"
UA="Mozilla/5.0 (lightandseek asset fetch)"

# itch.io slug, file name, sha256 of the zip the current figures.bin was baked from.
PACKS=(
  "universal-animation-library|Universal Animation Library[Standard].zip|cc73fc4e495b82958207316596317a3f40b9fa38065bde1027937452da537724"
  "universal-base-characters|Universal Base Characters[Standard].zip|fdbf1804c90dfc1ea03e992bff7da2dfd1a79318e13270a660180f9308455f40"
)

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

# fetch SLUG NAME DEST: one file from a free itch.io pack by Quaternius.
fetch() {
  local game="https://quaternius.itch.io/$1" name="$2" dest="$3"
  local jar page csrf dl_page upload_id url
  jar="$(mktemp)"
  page="$(curl -fsS -A "$UA" -c "$jar" "$game")"
  csrf="$(sed -n 's/.*<meta name="csrf_token" value="\([^"]*\)".*/\1/p' <<<"$page" | head -1)"
  [[ -n "$csrf" ]] || { echo "error: no csrf token on $game" >&2; return 1; }

  # The pack page hides its uploads; the download page it links to lists them.
  dl_page="$(curl -fsS -A "$UA" -b "$jar" -X POST --data-urlencode "csrf_token=$csrf" \
    "$game/download_url" | sed -n 's/.*"url":"\([^"]*\)".*/\1/p' | sed 's|\\/|/|g')"
  [[ -n "$dl_page" ]] || { echo "error: $game gave no download page" >&2; return 1; }
  upload_id="$(curl -fsS -A "$UA" -b "$jar" "$dl_page" \
    | awk -v RS='data-upload_id="' -v t="title=\"$name\"" 'NR > 1 && index($0, t) { sub(/".*/, ""); print; exit }')"
  [[ -n "$upload_id" ]] || { echo "error: no upload named '$name' on $game" >&2; return 1; }

  # Answers with a signed storage URL that expires within a minute, as the
  # top-level "url": first, after "external", or last: the download lightbox nested beside it
  # has "url"s of its own.
  url="$(curl -fsS -A "$UA" -b "$jar" -X POST --data-urlencode "csrf_token=$csrf" \
    "$game/file/$upload_id?source=view_game&as_props=1&after_download_lightbox=true" \
    | sed -n -e 's/^{"url":"\([^"]*\)".*/\1/p' -e 's/^{"external":[a-z]*,"url":"\([^"]*\)".*/\1/p' \
      -e 's/.*,"url":"\([^"]*\)"}$/\1/p' \
    | head -1 | sed 's|\\/|/|g')"
  rm -f "$jar"
  [[ -n "$url" ]] || { echo "error: no file URL for '$name'" >&2; return 1; }

  echo "==> Downloading $name"
  curl -fL --progress-bar -o "$dest.part" "$url"
  mv "$dest.part" "$dest"
}

mkdir -p "$CACHE"
for pack in "${PACKS[@]}"; do
  IFS='|' read -r slug name want <<<"$pack"
  zip="$CACHE/$name"
  if [[ -f "$zip" && "$(sha256 "$zip")" == "$want" ]]; then
    echo "==> Have $name"
    continue
  fi
  [[ -f "$zip" ]] || fetch "$slug" "$name" "$zip"
  got="$(sha256 "$zip")"
  if [[ "$got" != "$want" ]]; then
    echo "error: $name has sha256 $got, expected $want" >&2
    echo "       Quaternius may have updated the pack. Bake from it, check the figures" >&2
    echo "       (cargo run -p client --example kids), then update the hash in $0." >&2
    exit 1
  fi
done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
# Whole archives: unzip reads the brackets in member names as a pattern.
unzip -q -d "$WORK" "$CACHE/Universal Animation Library[Standard].zip"
unzip -q -d "$WORK" "$CACHE/Universal Base Characters[Standard].zip"
UAL="$WORK/Universal Animation Library[Standard]/Unreal-Godot"
UBC="$WORK/Universal Base Characters[Standard]"

echo "==> Baking $OUT"
(cd "$ROOT" && cargo run --release -p art --example bake_figures -- \
  "$UAL/UAL1_Standard.glb" \
  "$UAL/UAL1_Standard_RM.glb" \
  "$UBC" \
  "$OUT")
