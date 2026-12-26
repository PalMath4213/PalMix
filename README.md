# PalMix

**English** · [Italiano](README.it.md)

A free voice changer, noise remover and soundboard for your microphone, on Linux and Windows.

PalMix creates a virtual microphone that mixes your voice, the audio of one app and a soundboard. Pick it as
the input in Discord, OBS or any game, and everyone hears the result.

- **Voice changer**: 14 voices (demon, chipmunk, ghost, drunk, whisper…) and 12 effects you can combine
  (echo, megaphone, phone call, underwater, stadium…).
- **Noise removal**: fans, keyboard and hiss disappear, your voice stays. It runs entirely on your PC, in a light version
  for slow computers and a full one that removes more.
- **Soundboard**: search all of Myinstants and play sounds instantly, or add your own MP3 and WAV files. Each sound shows
  its waveform, so you see how loud it is before playing it: yellow is loud, red is very loud.
- **Share one app**: let others hear a video or music while you talk.
- **Hear yourself**: listen to your changed voice in your headphones, even while muted for everyone else.
- **Built-in updates**: one click, no reinstalling.
- **Phone remote**: scan a QR code and control everything from your phone.
- **Light**: a native app written in Rust, about 30 MB of memory and no graphics card needed.
- **No account needed**, and no data collection. English and Italian.

```
physical mic ──► noise removal ──► effects ──┐
one app (browser, music…) ───────────────────┼──► mixer ──► PalMixMic ──► Discord / game / OBS
soundboard ──────────────────────────────────┘
```

## Install

Download the file for your system from the **Releases** page.

| System | File | How |
|---|---|---|
| Bazzite, Fedora Atomic, any Linux with Flatpak | `PalMix-2.0.3.flatpak` | `flatpak install --user PalMix-2.0.3.flatpak` |
| Debian 12+, Ubuntu 24.04+, Mint 22+ | `palmix_2.0.3_amd64.deb` | `sudo apt install ./palmix_2.0.3_amd64.deb` |
| Any Linux with PipeWire | `PalMix-2.0.3-linux-x86_64.zip` | extract, then `bash install.sh` (`--remove` to uninstall) |
| Any Linux with PipeWire, **without installing** | `PalMix-2.0.3-x86_64.AppImage` | make it executable (file properties, or `chmod +x`), then double-click |
| Windows 10/11 | `PalMix-2.0.3-setup.exe` | double-click |

### From the terminal

**Bazzite, Fedora and any Linux with Flatpak**

```bash
curl -fLO https://github.com/PalMath4213/PalMix/releases/download/v2.0.3/PalMix-2.0.3.flatpak
flatpak install --user ./PalMix-2.0.3.flatpak
flatpak run org.palmix.PalMix
```

**Debian, Ubuntu, Mint**

```bash
curl -fLO https://github.com/PalMath4213/PalMix/releases/download/v2.0.3/palmix_2.0.3_amd64.deb
sudo apt install ./palmix_2.0.3_amd64.deb
```

**Without installing (AppImage)**

```bash
curl -fLO https://github.com/PalMath4213/PalMix/releases/download/v2.0.3/PalMix-2.0.3-x86_64.AppImage
chmod +x PalMix-2.0.3-x86_64.AppImage
./PalMix-2.0.3-x86_64.AppImage
```

### Uninstall

**Flatpak**

```bash
flatpak uninstall --user org.palmix.PalMix
```

**Debian, Ubuntu, Mint**

```bash
sudo apt remove palmix
```

**AppImage**: delete the file

```bash
rm PalMix-2.0.3-x86_64.AppImage
```

**Zip**: `bash install.sh --remove` from the extracted folder. **Windows**: Settings → Apps → PalMix → Uninstall.

Close PalMix first, even if it is running in the background. Your sounds and settings are kept in case you install it again.

To delete sounds and settings as well (they cannot be recovered):

```bash
# Flatpak
flatpak uninstall --user --delete-data org.palmix.PalMix
```

```bash
# .deb, zip or AppImage
rm -r ~/.local/share/palmix ~/.config/palmix
```

### Requirements

**Linux** needs PipeWire, the default on current distributions. The zip and the AppImage also use a few of its tools,
which may be missing:

- Fedora: `sudo dnf install pipewire-utils pulseaudio-utils pipewire-jack-audio-connection-kit`
- Debian, Ubuntu: `sudo apt install pipewire-bin pipewire-pulse pulseaudio-utils pipewire-jack`
- Arch: `sudo pacman -S pipewire-pulse pipewire-jack libpulse`

To remove the AppImage, delete the file. Sounds and settings stay in `~/.local/share/palmix` and `~/.config/palmix`.

**Windows is experimental**: it has had little testing on real PCs, so feedback is welcome. The virtual
microphone comes from [VB-CABLE](https://vb-audio.com/Cable/), a free driver you install separately; in
Discord choose `CABLE Output` as the input. The installer isn't signed, so SmartScreen may show a warning.

## Use

1. Turn on the microphone and choose your physical one.
2. In Discord, OBS or your game, choose `PalMixMic` as the input (`CABLE Output` on Windows).
3. To share a video or music, start it and choose that app under *PC audio*.

Good to know:

- Click a sound to play it, click again to stop it. **Esc** stops them all, **1–9** play your first nine
  favorites, **/** opens the search.
- Turn off Discord's own noise suppression (Krisp): it mistakes music and effects for noise. Use PalMix's
  instead, which only touches your voice (the full version adds about 35 ms of delay).
- Don't choose Discord as the shared app, or others will hear themselves.
- When you close the window you can quit PalMix or keep it running in the background.
- PalMix looks for new versions on GitHub when it starts and every six hours. Nothing is installed until you press
  *Update and restart*.
- Pick a color at the bottom of the controls. For any color, four layouts and three sound styles, there is a separate
  program derived from this one, [PalMix Themes](https://github.com/PalMath4213/PalMix-Themes): it changes PalMix while you
  watch.
- PalMix follows your system language. You can change it at the bottom of the controls.

## Phone remote

Press the phone button and scan the QR code, with the phone on the same network. The code contains an access
key: don't share it. The connection is plain HTTP, so use it only on networks you trust. If your phone can't
connect, open the port until the next firewall restart:

    sudo firewall-cmd --add-port=8000/tcp

## Build

On Linux, with [Rust](https://rustup.rs) and the fontconfig headers (`libfontconfig1-dev`, `fontconfig-devel`):

    bash lib/fetch.sh linux                  # full noise removal
    PALMIX_BASE=. cargo run --release
    cargo run --release -- --clean           # removes a virtual microphone left behind by a crash

To build the packages you need podman, flatpak and the Freedesktop 25.08 runtime:

    bash packaging/build.sh                 # all of them
    bash packaging/build.sh zip deb         # only some

Every release must include the two `PalMix-X.Y.Z-update-rN-*.gz` files (the `update` target): they're what the built-in
updater downloads. The version is in `Cargo.toml`, `N` is `RUNTIME` in `src/updates.rs`.

The `*-launcher.*` files are the edition that PalLauncher installs: same program, plus an empty `lib/launcher` file that turns
the built-in updater off, because PalLauncher does the updating. For a manual download use the files without `-launcher`.

The window is made with [Slint](https://slint.dev) (`ui/`), the phone page is plain HTML and JavaScript (`static/`). Code
comments are in Italian. Translations live in `src/en.rs` and `static/i18n.js`.

If you hear crackling: `PIPEWIRE_LATENCY=512/48000 palmix`.

## License

[GPL-3.0](LICENSE). Noise removal is [RNNoise](https://github.com/xiph/rnnoise) through
[nnnoiseless](https://github.com/jneem/nnnoiseless) (BSD) and
[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) 0.5.6 (MIT/Apache); the Geist font is OFL. The other libraries are
listed with their licenses in `LICENSES-THIRD-PARTY.txt`, inside the packages.

PalMix is not affiliated with Myinstants, Discord, Voicemod, Krisp or VB-Audio. Sounds on Myinstants belong
to their respective authors.
