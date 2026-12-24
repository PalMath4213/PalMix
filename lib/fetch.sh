#!/usr/bin/env bash
# Downloads the official DeepFilterNet library (noise removal) and checks it.
#   lib/fetch.sh linux | windows
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
url=https://github.com/Rikorose/DeepFilterNet/releases/download/v0.5.6
case "${1:-linux}" in
  linux) file=libdeep_filter.so remote=libdeep_filter_ladspa-0.5.6-x86_64-unknown-linux-gnu.so
         sha=2ca3205c2911d389604a826a240e745597d50252b5cab81c8248252b335e2236 ;;
  windows) file=deep_filter.dll remote=deep_filter_ladspa-0.5.6-x86_64-pc-windows-msvc.dll
         sha=f97e34275eb884b6076a96d261683d2a43c6b2d97ddf9e346bc06f7c8057eb04 ;;
  *) echo "linux | windows" >&2; exit 2 ;;
esac
[ ! -f "$file" ] || exit 0
curl -fL --retry 3 -o "$file.part" "$url/$remote"
echo "$sha  $file.part" | sha256sum -c --quiet
mv "$file.part" "$file"
