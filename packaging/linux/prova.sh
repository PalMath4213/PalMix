#!/usr/bin/env bash
# Apre PalMix senza installarlo. Usa un microfono, impostazioni e suoni suoi:
# non tocca il PalMix installato e può stare aperto insieme a lui.
set -euo pipefail
here="$(dirname "$(readlink -f "$0")")"
export PALMIX_NAME=PalMixProva PALMIX_APP_ID=org.palmix.Prova
export PALMIX_CONFIG="$here/dati/config.json" PALMIX_SOUNDS="$here/dati/sounds" PALMIX_WINDOW="$here/dati/finestra"
export PYTHONDONTWRITEBYTECODE=1
exec "$here/programma/python/bin/python3" -s -m palmix --port 8020 "$@"
