#!/usr/bin/env bash
# ./run.sh            apre la finestra di PalMix
# ./run.sh --lan      anche dal telefono
# ./run.sh clean      rimuove un microfono virtuale rimasto dopo un crash
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
[ -x .venv/bin/python ] || python3 -m venv .venv
.venv/bin/python -c 'import jack, pedalboard, fastapi, uvicorn, segno, certifi' 2>/dev/null || .venv/bin/pip install -r requirements.txt
[ -f lib/libdeep_filter.so ] || bash lib/fetch.sh linux || echo "Noise removal not available: download failed" >&2
[ "${1:-}" = clean ] && exec .venv/bin/python -m palmix.pipewire
exec .venv/bin/python -m palmix "$@"
