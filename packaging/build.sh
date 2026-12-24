#!/usr/bin/env bash
# Crea i pacchetti in packaging/dist.
#   ./packaging/build.sh                 tutti
#   ./packaging/build.sh zip deb         solo alcuni (zip deb flatpak exe update)
#   ./packaging/build.sh prova           cartella da provare senza installare
# Servono: python3, curl, podman, flatpak con org.gnome.Platform 51.
set -euo pipefail
ID=org.palmix.PalMix
RUNTIME=51
PY=3.13
REL=https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.13.18%2B20261215-x86_64
LINUX_SHA=ff74eb4cbfedf13968cb04545b4626bbcd1c05bf976f7dbaa625cb5143ef44b7
WIN_SHA=8eeb270d51cc9cd544cb6c314719f170b251859b61016ec7915494d016ef5932

here="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
root="$(dirname "$here")"
VERSION="$(sed -n 's/^__version__ = "\(.*\)"$/\1/p' "$root/palmix/__init__.py")"
UPDATE_RUNTIME="$(sed -n 's/^RUNTIME = \([0-9]*\)$/\1/p' "$root/palmix/__init__.py")"
[ -n "$VERSION" ] && [ -n "$UPDATE_RUNTIME" ]
dist="$here/dist"
cache="${PALMIX_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/palmix-build}"
work="$(mktemp -d)"
trap 'rm -rf -- "${work:?}"' EXIT
mkdir -p "$dist" "$cache"
[ $# -gt 0 ] || set -- zip deb flatpak exe update
image="${PALMIX_IMAGE:-}"

fetch() {  # url sha file
  [ -f "$cache/$3" ] || curl -fL --retry 3 -o "$cache/$3" "$1"
  echo "$2  $cache/$3" | sha256sum -c --quiet
}

tools() {
  [ -n "$image" ] || { podman build -q -t localhost/palmix-tools -f "$here/Containerfile" "$here"; image=localhost/palmix-tools; }
}

app_files() {  # destinazione, libreria antirumore, sistema
  mkdir -p "$1/palmix"
  cp "$root"/palmix/*.py "$1/palmix/"
  cp -r "$root/static" "$1/"
  bash "$root/lib/fetch.sh" "$3"
  mkdir "$1/lib"
  cp "$root/lib/$2" "$root/lib/LICENSE-DeepFilterNet.txt" "$1/lib/"
  cp "$root/LICENSE" "$1/"
}

linux_payload() {  # Python + librerie + PalMix, uguale per zip, deb e flatpak
  [ ! -d "$work/linux" ] || return 0
  fetch "$REL-unknown-linux-gnu-install_only_stripped.tar.gz" "$LINUX_SHA" linux.tgz
  mkdir "$work/full" "$work/linux"
  tar xzf "$cache/linux.tgz" -C "$work/full"
  local full="$work/full/python" py="$work/linux/python"
  "$full/bin/python3" -m pip install -q --no-compile --disable-pip-version-check --no-warn-script-location -r "$root/requirements.txt"
  # si copia solo ciò che serve: niente Tk, test, pip, né collegamenti simbolici (gli zip li perdono)
  python3 - "$full" "$py" "$PY" <<'P'
import shutil, sys
from pathlib import Path
full, py, version = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
skip = {"idlelib", "tkinter", "turtledemo", "ensurepip", "test", "tests", "pip", "__pycache__", "include"}
def ignore(folder, names):
    return [n for n in names if n in skip or n.startswith(("config-", "_tkinter", "pip-")) or (Path(folder) / n).is_symlink()]
shutil.copytree(full / "lib" / f"python{version}", py / "lib" / f"python{version}", ignore=ignore)
(py / "bin").mkdir()
shutil.copy2(full / "bin" / f"python{version}", py / "bin" / "python3")
for lib in (full / "lib").glob("libpython*.so*"):
    if not lib.is_symlink():
        shutil.copy2(lib, py / "lib")
P
  # pedalboard ne ha bisogno ma non tutte le distro ce l'hanno
  tools
  podman run --rm "$image" cat /usr/lib/x86_64-linux-gnu/libatomic.so.1 > "$py/lib/python$PY/site-packages/pedalboard.libs/libatomic.so.1"
  app_files "$work/linux/app" libdeep_filter.so linux
  echo "../../../../app" > "$py/lib/python$PY/site-packages/palmix-app.pth"
  "$py/bin/python3" -m compileall -q --invalidation-mode unchecked-hash "$py/lib" "$work/linux/app" >/dev/null || true
  PALMIX_ACTIVE= "$py/bin/python3" -s -c 'import palmix.engine, uvicorn, fastapi, segno'
}

make_zip() {
  linux_payload
  local d="$work/zip/PalMix-$VERSION"
  mkdir -p "$d"
  cp -r "$work/linux/." "$d/"
  cp "$here"/linux/{install.sh,README.txt,org.palmix.PalMix.desktop} "$d/"
  cp "$here/icon.png" "$d/palmix.png"
  chmod +x "$d/install.sh"
  (cd "$work/zip" && python3 - "$dist/PalMix-$VERSION-linux-x86_64.zip" <<'P'
import os, sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for base, dirs, files in os.walk("."):
        dirs.sort()
        for f in sorted(files):
            z.write(os.path.join(base, f))  # conserva i permessi di esecuzione
P
  )
}

make_prova() {
  linux_payload
  local d="$dist/PalMix-prova"
  [ ! -e "$d" ] || { echo "$d esiste già" >&2; exit 1; }
  mkdir "$d"
  cp -r "$work/linux" "$d/programma"
  cp "$here/linux/prova.sh" "$d/Avvia PalMix di prova.sh"
  cp "$here/linux/PROVA.txt" "$d/LEGGIMI.txt"
  chmod +x "$d/Avvia PalMix di prova.sh"
}

make_deb() {
  linux_payload
  tools
  local d="$work/deb"
  mkdir -p "$d"/{DEBIAN,opt/palmix,usr/bin,usr/share/applications,usr/share/icons/hicolor/256x256/apps,usr/share/doc/palmix}
  cp -r "$work/linux/." "$d/opt/palmix/"
  printf '#!/bin/sh\nexec /opt/palmix/python/bin/python3 -s -m palmix "$@"\n' > "$d/usr/bin/palmix"
  cp "$here/linux/org.palmix.PalMix.desktop" "$d/usr/share/applications/"
  cp "$here/icon.png" "$d/usr/share/icons/hicolor/256x256/apps/$ID.png"
  cp "$root/README.md" "$d/usr/share/doc/palmix/"
  cat > "$d/DEBIAN/control" <<C
Package: palmix
Version: $VERSION
Architecture: amd64
Maintainer: PalMix <palmix@localhost>
Installed-Size: $(du -sk "$d/opt" | cut -f1)
Depends: libc6 (>= 2.28), libstdc++6, pipewire (>= 0.3.48), pipewire-bin, pipewire-pulse, pipewire-jack | pipewire-audio-client-libraries, pulseaudio-utils, wireplumber | pipewire-media-session, xdg-utils, python3-gi, gir1.2-gtk-4.0, gir1.2-webkit-6.0
Section: sound
Priority: optional
Description: Microphone mixer with voice changer, noise removal and soundboard
 Creates a virtual microphone that mixes your voice (with effects and noise
 removal), the audio of one app and a soundboard connected to Myinstants.
 It can also be controlled from your phone.
C
  find "$d" -type d -exec chmod 755 {} +
  find "$d" -type f -exec chmod 644 {} +
  chmod 755 "$d/usr/bin/palmix" "$d/opt/palmix/python/bin/python3"
  podman run --rm --security-opt label=disable -v "$d:/src:ro" -v "$dist:/out" "$image" \
    dpkg-deb --root-owner-group -Zxz --build /src "/out/palmix_${VERSION}_amd64.deb" >/dev/null
}

make_flatpak() {
  linux_payload
  local d="$work/flatpak"
  flatpak build-init "$d" $ID org.gnome.Platform org.gnome.Platform $RUNTIME
  cp -r "$work/linux/." "$d/files/"
  mkdir -p "$d"/files/{bin,share/applications,share/icons/hicolor/256x256/apps}
  printf '#!/bin/sh\nexec /app/python/bin/python3 -s -m palmix "$@"\n' > "$d/files/bin/palmix"
  chmod +x "$d/files/bin/palmix"
  cp "$here/linux/$ID.desktop" "$d/files/share/applications/$ID.desktop"
  cp "$here/icon.png" "$d/files/share/icons/hicolor/256x256/apps/$ID.png"
  flatpak build-finish "$d" --command=palmix --share=network --share=ipc --socket=wayland --socket=fallback-x11 --device=dri \
    --socket=pulseaudio --filesystem=xdg-run/pipewire-0
  flatpak build-export "$work/repo" "$d" stable >/dev/null
  flatpak build-bundle "$work/repo" "$dist/PalMix-$VERSION.flatpak" $ID stable \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
}

make_update() {  # solo il codice: lo scarica l'aggiornatore integrato
  python3 - "$root" "$dist/PalMix-$VERSION-update-r$UPDATE_RUNTIME.zip" <<'P'
import sys, zipfile
from pathlib import Path
root = Path(sys.argv[1])
with zipfile.ZipFile(sys.argv[2], "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for f in [*sorted(root.glob("palmix/*.py")), *sorted(root.glob("static/*")), root / "LICENSE"]:
        z.write(f, f.relative_to(root).as_posix())
P
}

make_exe() {
  tools
  fetch "$REL-pc-windows-msvc-install_only_stripped.tar.gz" "$WIN_SHA" win.tgz
  mkdir "$work/winfull" "$work/win"
  tar xzf "$cache/win.tgz" -C "$work/winfull"
  python3 -m venv "$work/pip"
  # i filtri "sys_platform" di requirements.txt guardano il PC di chi compila: si applicano a mano
  sed -n '/linux/d; s/;.*//; /^proc-tap/!p' "$root/requirements.txt" > "$work/win.txt"
  printf '%s\n' colorama comtypes psutil pythonnet msvc-runtime >> "$work/win.txt"
  local for_win=(install --platform win_amd64 --python-version $PY --implementation cp --only-binary :all: --no-compile -q --disable-pip-version-check)
  # proxy_tools (usato da pywebview) esiste solo come sorgente: è Python puro, si compila qui
  "$work/pip/bin/python" -m pip wheel -q --no-deps --disable-pip-version-check -w "$work/wheels" proxy_tools
  "$work/pip/bin/python" -m pip "${for_win[@]}" --find-links "$work/wheels" --target "$work/winlibs" -r "$work/win.txt"
  # di proc-tap serve solo il modulo nativo: il resto richiederebbe scipy
  "$work/pip/bin/python" -m pip "${for_win[@]}" --no-deps --target "$work/proctap" "proc-tap>=1.1"
  python3 - "$work" <<'P'
import shutil, sys
from pathlib import Path
work = Path(sys.argv[1])
full, py = work / "winfull/python", work / "win/python"
skip = {"idlelib", "tkinter", "turtledemo", "ensurepip", "test", "tests", "pip", "__pycache__", "include", "libs", "tcl", "Scripts", "bin", "share", "_tkinter.pyd"}
def ignore(folder, names):
    return [n for n in names if n in skip or n.startswith(("pip-", "tcl8", "tk8", "tcl9", "tk9"))]
shutil.copytree(full, py, ignore=ignore)
packages = py / "Lib/site-packages"
shutil.copytree(work / "winlibs", packages, ignore=ignore, dirs_exist_ok=True)
# le DLL di Visual C++ vanno accanto a python.exe: è l'unico posto dove le trovano tutti i moduli
for f in list(packages.glob("*.dll")):
    if not (py / f.name).exists():
        shutil.copy2(f, py)
    f.unlink()
assert (py / "msvcp140.dll").exists()
shutil.copy2(packages / "webview/lib/runtimes/win-x64/native/WebView2Loader.dll", py)
(packages / "proctap").mkdir()
(packages / "proctap/__init__.py").write_text("")
for f in (work / "proctap/proctap").glob("_native*.pyd"):
    shutil.copy2(f, packages / "proctap")
for f in (work / "proctap").glob("proc_tap-*.dist-info/licenses/LICENSE"):
    shutil.copy2(f, packages / "proctap")
(packages / "palmix-app.pth").write_text("..\\..\\..\\app\n")
P
  app_files "$work/win/app" deep_filter.dll windows
  cp "$here/windows/palmix.ico" "$work/win/"
  podman run --rm --security-opt label=disable -v "$work/win:/src:ro" -v "$here/windows:/nsi:ro" -v "$dist:/out" "$image" \
    makensis -V2 -INPUTCHARSET UTF8 -DVERSION=$VERSION -DSRC=/src "-DOUT=/out/PalMix-$VERSION-setup.exe" /nsi/palmix.nsi
}

for t in "$@"; do echo "== $t"; "make_$t"; done
ls -lh "$dist"
