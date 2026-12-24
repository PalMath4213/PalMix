#!/usr/bin/env bash
# Installs PalMix for your user only, no admin rights needed.
#   bash install.sh            install or update
#   bash install.sh --remove   uninstall (sounds and settings are kept)
set -euo pipefail
say() { case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in it*) echo "$2" ;; *) echo "$1" ;; esac; }  # English, italiano
here="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
app="${HOME:?}/.local/opt/palmix"
bin="$HOME/.local/bin/palmix"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop="$data/applications/org.palmix.PalMix.desktop"
icon="$data/icons/hicolor/256x256/apps/org.palmix.PalMix.png"
old=("$data/applications/palmix.desktop" "$data/icons/hicolor/256x256/apps/palmix.png")  # versione 1.0

is_palmix() { [ -f "$app/app/palmix/server.py" ] || { [ -f "$app/palmix" ] && [ -f "$app/lib/libdeep_filter.so" ]; }; }  # 1.x o 2.x

remove_app() {  # solo se è davvero una cartella di PalMix
  if is_palmix; then rm -rf -- "${HOME:?}/.local/opt/palmix"; fi
}

if [ "${1:-}" = --remove ] || [ "${1:-}" = --rimuovi ]; then
  remove_app
  rm -f -- "$bin" "$desktop" "$icon" "${old[@]}"
  say "PalMix removed. Sounds and settings are still in $data/palmix and ${XDG_CONFIG_HOME:-$HOME/.config}/palmix" \
      "PalMix rimosso. Suoni e impostazioni sono ancora in $data/palmix e ${XDG_CONFIG_HOME:-$HOME/.config}/palmix"
  exit
fi

missing=()
for c in pactl pw-link pw-dump; do command -v "$c" >/dev/null || missing+=("$c"); done
compgen -G "/usr/lib*/pipewire-*/jack/libjack.so.0" >/dev/null || compgen -G "/usr/lib/*/pipewire-*/jack/libjack.so.0" >/dev/null || missing+=("PipeWire libjack")
if [ ${#missing[@]} -gt 0 ]; then
  say "Missing: ${missing[*]}" "Mancano: ${missing[*]}"
  echo "  Fedora:         sudo dnf install pipewire-utils pulseaudio-utils pipewire-jack-audio-connection-kit"
  echo "  Debian/Ubuntu:  sudo apt install pipewire-bin pipewire-pulse pulseaudio-utils pipewire-jack"
  echo "  Arch:           sudo pacman -S pipewire-pulse pipewire-jack libpulse"
  exit 1
fi

if [ -e "$app" ] && ! is_palmix; then
  say "$app already exists and is not PalMix: move it and try again." "$app esiste già e non è PalMix: spostala e riprova." >&2
  exit 1
fi
mkdir -p "$(dirname "$app")" "$(dirname "$bin")" "$(dirname "$desktop")" "$(dirname "$icon")"
remove_app
rm -f -- "${old[@]}"
mkdir "$app"
cp -r "$here"/{palmix,lib,LICENSE.txt,LICENSES-THIRD-PARTY.txt} "$app/"
chmod +x "$app/palmix"
cp "$here/palmix.png" "$icon"
rm -f -- "$bin"
ln -s "$app/palmix" "$bin"
sed "s|^Exec=.*|Exec=\"$bin\"|" "$here/org.palmix.PalMix.desktop" > "$desktop"
update-desktop-database "$data/applications" 2>/dev/null || true
say "Done. Open PalMix from your applications menu, or with: $bin" "Fatto. Apri PalMix dal menu delle applicazioni, oppure con: $bin"
