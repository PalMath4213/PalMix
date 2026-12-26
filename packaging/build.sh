#!/usr/bin/env bash
# Crea i pacchetti in packaging/dist.
#   ./packaging/build.sh                 tutti
#   ./packaging/build.sh zip deb         solo alcuni (zip deb flatpak appimage exe update)
#   ./packaging/build.sh flatpak-launcher appimage-launcher exe-launcher   quelli che installa PalLauncher
#   ./packaging/build.sh prova           cartella da provare senza installare
# Servono: python3, curl, podman, flatpak con org.freedesktop.Platform 25.08.
set -euo pipefail
ID=org.palmix.PalMix
RUNTIME=25.08
WIN=x86_64-pc-windows-gnu

here="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
root="$(dirname "$here")"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)"
UPDATE_RUNTIME="$(sed -n 's/^const RUNTIME: u32 = \([0-9]*\);.*/\1/p' "$root/src/updates.rs")"
[ -n "$VERSION" ] && [ -n "$UPDATE_RUNTIME" ]
dist="$here/dist"
cache="${PALMIX_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/palmix-build}"
work="$(mktemp -d)"
trap 'rm -rf -- "${work:?}"' EXIT
mkdir -p "$dist" "$cache"
[ $# -gt 0 ] || set -- zip deb flatpak appimage exe update flatpak-launcher appimage-launcher exe-launcher

tool() {  # compile|tools, comando nel contenitore; il progetto si legge soltanto
  local image=localhost/palmix-$1
  [ -f "$work/$1.image" ] || podman build -q --target "$1" -t "$image" -f "$here/Containerfile" "$here" > "$work/$1.image"
  shift
  podman run --rm --security-opt label=disable -v "$root:/palmix:ro" -v "$cache:/cache" -v "$work:/work" -v "$dist:/out" -w /palmix \
    -e CARGO_HOME=/cache/cargo -e CARGO_TARGET_DIR=/cache/target -e RUSTFLAGS="--remap-path-prefix=/cache/cargo=/cargo" "$image" "$@"
}

compile() {  # target
  [ ! -f "$work/$1.done" ] || return 0
  tool compile cargo build --release --locked --target "$1" --bin palmix
  tool compile cargo metadata --format-version 1 --locked --filter-platform "$1" > "$work/$1.json"
  sed -i "s|\"/cache/|\"$cache/|g" "$work/$1.json"
  touch "$work/$1.done"
}

app_files() {  # destinazione, target, eseguibile, libreria antirumore, sistema
  compile "$2"
  mkdir -p "$1/lib"
  cp "$cache/target/$2/release/$3" "$1/"
  bash "$root/lib/fetch.sh" "$5"
  cp "$root/lib/$4" "$root/lib/LICENSE-DeepFilterNet.txt" "$1/lib/"
  cp "$root/LICENSE" "$1/LICENSE.txt"
  python3 "$here/licenses.py" "$work/$2.json" "$1/LICENSES-THIRD-PARTY.txt"
  cat "$root/static/font-LICENSE.txt" >> "$1/LICENSES-THIRD-PARTY.txt"
}

LINUX=x86_64-unknown-linux-gnu
linux_payload() {  # uguale per zip, deb, flatpak e AppImage
  [ -d "$work/linux" ] || app_files "$work/linux" $LINUX palmix libdeep_filter.so linux
}

# Con questo segno PalMix non cerca aggiornamenti: li fa PalLauncher.
launcher_mark() {  # cartella del programma, "-launcher" o niente
  [ -z "$2" ] || touch "$1/lib/launcher"
}
make_flatpak-launcher() { make_flatpak -launcher; }
make_appimage-launcher() { make_appimage -launcher; }
make_exe-launcher() { make_exe -launcher; }

make_zip() {
  linux_payload
  local d="$work/zip/PalMix-$VERSION"
  mkdir -p "$d"
  cp -r "$work/linux/." "$d/"
  cp "$here"/linux/{install.sh,README.txt,$ID.desktop} "$d/"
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
  local d="$work/deb"
  mkdir -p "$d"/{DEBIAN,opt/palmix,usr/bin,usr/share/applications,usr/share/icons/hicolor/256x256/apps,usr/share/doc/palmix}
  cp -r "$work/linux/." "$d/opt/palmix/"
  cp "$here/linux/$ID.desktop" "$d/usr/share/applications/"
  cp "$here/icon.png" "$d/usr/share/icons/hicolor/256x256/apps/$ID.png"
  cp "$root/README.md" "$d/usr/share/doc/palmix/"
  cat > "$d/DEBIAN/control" <<C
Package: palmix
Version: $VERSION
Architecture: amd64
Maintainer: PalMix <palmix@localhost>
Installed-Size: $(du -sk "$d/opt" | cut -f1)
Depends: libc6 (>= 2.31), libgcc-s1, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libwayland-client0, pipewire (>= 0.3.48), pipewire-bin, pipewire-pulse, pipewire-jack | pipewire-audio-client-libraries, pulseaudio-utils, wireplumber | pipewire-media-session, xdg-utils
Recommends: xdg-desktop-portal
Section: sound
Priority: optional
Description: Microphone mixer with voice changer, noise removal and soundboard
 Creates a virtual microphone that mixes your voice (with effects and noise
 removal), the audio of one app and a soundboard connected to Myinstants.
 It can also be controlled from your phone.
C
  find "$d" -type d -exec chmod 755 {} +
  find "$d" -type f -exec chmod 644 {} +
  chmod 755 "$d/opt/palmix/palmix"
  ln -s /opt/palmix/palmix "$d/usr/bin/palmix"
  tool tools dpkg-deb --root-owner-group -Zxz --build /work/deb "/out/palmix_${VERSION}_amd64.deb" >/dev/null
}

make_flatpak() {  # [-launcher]
  linux_payload
  local d="$work/flatpak${1-}"
  flatpak build-init "$d" $ID org.freedesktop.Platform org.freedesktop.Platform $RUNTIME
  mkdir -p "$d"/files/{bin,palmix,share/applications,share/icons/hicolor/256x256/apps}
  cp -r "$work/linux/." "$d/files/palmix/"
  launcher_mark "$d/files/palmix" "${1-}"
  ln -s ../palmix/palmix "$d/files/bin/palmix"
  cp "$here/linux/$ID.desktop" "$d/files/share/applications/"
  cp "$here/icon.png" "$d/files/share/icons/hicolor/256x256/apps/$ID.png"
  flatpak build-finish "$d" --command=palmix --share=network --share=ipc --socket=wayland --socket=fallback-x11 \
    --socket=pulseaudio --filesystem=xdg-run/pipewire-0
  flatpak build-export "$work/repo${1-}" "$d" stable >/dev/null
  flatpak build-bundle "$work/repo${1-}" "$dist/PalMix-$VERSION${1-}.flatpak" $ID stable \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
}

make_appimage() {  # un file solo: il runtime ufficiale (fisso) seguito dal programma compresso
  linux_payload
  local n="appimage${1-}"
  local d="$work/$n" runtime="$cache/appimage-runtime-20251108"
  local out="$dist/PalMix-$VERSION-x86_64${1-}.AppImage"
  if [ ! -f "$runtime" ]; then
    curl -fL --retry 3 -o "$runtime.part" https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
    echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $runtime.part" | sha256sum -c --quiet
    mv "$runtime.part" "$runtime"
  fi
  mkdir "$d"
  cp -r "$work/linux/." "$d/"
  launcher_mark "$d" "${1-}"
  cat "$here/linux/appimage-LICENSE.txt" >> "$d/LICENSES-THIRD-PARTY.txt"
  { cat "$here/linux/$ID.desktop"; echo "X-AppImage-Version=$VERSION"; } > "$d/$ID.desktop"
  cp "$here/icon.png" "$d/$ID.png"
  ln -s $ID.png "$d/.DirIcon"
  ln -s palmix "$d/AppRun"
  chmod -R u=rwX,go=rX "$d"
  tool tools mksquashfs "/work/$n" "/work/$n.squashfs" -root-owned -noappend -no-progress -quiet \
    -comp zstd -Xcompression-level 22 -b 1M
  cat "$runtime" "$work/$n.squashfs" > "$out"
  chmod 755 "$out"
}

make_update() {  # solo il programma: lo scarica l'aggiornatore integrato
  compile $LINUX
  compile $WIN
  gzip -9nc "$cache/target/$LINUX/release/palmix" > "$dist/PalMix-$VERSION-update-r$UPDATE_RUNTIME-linux.gz"
  gzip -9nc "$cache/target/$WIN/release/palmix.exe" > "$dist/PalMix-$VERSION-update-r$UPDATE_RUNTIME-windows.gz"
}

make_exe() {
  local w="win${1-}"
  app_files "$work/$w" $WIN palmix.exe deep_filter.dll windows
  launcher_mark "$work/$w" "${1-}"
  tool tools makensis -V2 -INPUTCHARSET UTF8 -DVERSION=$VERSION "-DSRC=/work/$w" "-DICON=/palmix/packaging/windows/palmix.ico" \
    "-DOUT=/out/PalMix-$VERSION-setup${1-}.exe" /palmix/packaging/windows/palmix.nsi
}

for t in "$@"; do echo "== $t"; "make_$t"; done
ls -lh "$dist"
