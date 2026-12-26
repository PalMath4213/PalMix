# PalMix

[English](README.md) · **Italiano**

Microfono virtuale `PalMixMic` = microfono fisico (senza rumore, con effetti) + audio di un'app + soundboard.

    mic fisico ──► effetti ──┐
    browser ─────────────────┼──► mixer ──► PalMixMic ──► Discord / gioco / OBS
       └──► le tue cuffie    │
    soundboard ──────────────┘
       └──► cuffie, se "Monitor" è attivo

## Installazione

Scarica il file per il tuo sistema dalla pagina **Releases**.

| Sistema | File | Come |
|---|---|---|
| Bazzite, Fedora Atomic, qualsiasi Linux con Flatpak | `PalMix-2.0.2.flatpak` | `flatpak install --user PalMix-2.0.2.flatpak` |
| Debian, Ubuntu, Mint | `palmix_2.0.2_amd64.deb` | `sudo apt install ./palmix_2.0.2_amd64.deb` |
| Qualsiasi Linux con PipeWire | `PalMix-2.0.2-linux-x86_64.zip` | estrai, poi `bash install.sh` (`--remove` per togliere) |
| Qualsiasi Linux con PipeWire, **senza installare** | `PalMix-2.0.2-x86_64.AppImage` | rendilo eseguibile (proprietà del file, o `chmod +x`), poi doppio clic |
| Windows 10/11 | `PalMix-2.0.2-setup.exe` | doppio clic |

### Dal terminale

**Bazzite, Fedora e qualsiasi Linux con Flatpak**

```bash
curl -fLO https://github.com/PalMath4213/PalMix/releases/download/v2.0.2/PalMix-2.0.2.flatpak
flatpak install --user ./PalMix-2.0.2.flatpak
flatpak run org.palmix.PalMix
```

**Debian, Ubuntu, Mint**

```bash
curl -fLO https://github.com/PalMath4213/PalMix/releases/download/v2.0.2/palmix_2.0.2_amd64.deb
sudo apt install ./palmix_2.0.2_amd64.deb
```

**Senza installare (AppImage)**

```bash
curl -fLO https://github.com/PalMath4213/PalMix/releases/download/v2.0.2/PalMix-2.0.2-x86_64.AppImage
chmod +x PalMix-2.0.2-x86_64.AppImage
./PalMix-2.0.2-x86_64.AppImage
```

### Disinstallare

**Flatpak**

```bash
flatpak uninstall --user org.palmix.PalMix
```

**Debian, Ubuntu, Mint**

```bash
sudo apt remove palmix
```

**AppImage**: cancella il file

```bash
rm PalMix-2.0.2-x86_64.AppImage
```

**Zip**: `bash install.sh --remove` dalla cartella estratta. **Windows**: Impostazioni → App → PalMix → Disinstalla.

Prima chiudi PalMix, anche se è in sottofondo. Suoni e impostazioni restano, nel caso lo reinstalli.

Per cancellare anche suoni e impostazioni (non si recuperano):

```bash
# Flatpak
flatpak uninstall --user --delete-data org.palmix.PalMix
```

```bash
# .deb, zip o AppImage
rm -r ~/.local/share/palmix ~/.config/palmix
```

### Requisiti

Lo zip e l'AppImage usano alcuni strumenti di PipeWire, che potrebbero mancare:

- Fedora: `sudo dnf install pipewire-utils pulseaudio-utils pipewire-jack-audio-connection-kit`
- Debian, Ubuntu: `sudo apt install pipewire-bin pipewire-pulse pulseaudio-utils pipewire-jack`
- Arch: `sudo pacman -S pipewire-pulse pipewire-jack libpulse`

Per togliere l'AppImage basta cancellare il file. Suoni e impostazioni restano in `~/.local/share/palmix` e `~/.config/palmix`.

Su Windows il microfono virtuale lo fornisce [VB-CABLE](https://vb-audio.com/Cable/), un driver
gratuito da installare a parte. In Discord scegli `CABLE Output` come ingresso. L'installer non è
firmato, quindi SmartScreen può mostrare un avviso.

Usa una sola copia di PalMix alla volta. Con i pacchetti, suoni e impostazioni stanno nella tua
cartella utente: il pulsante **Apri cartella** la mostra.

PalMix si apre in una finestra sua. Con la X scegli se chiuderlo, spegnendo anche il microfono virtuale,
o lasciarlo in sottofondo: resta acceso e comandabile dal telefono, e torna aprendolo dal menu.
Dal browser del PC non si può usare: risponde solo alla sua finestra (e al
telefono, se lo colleghi). È un programma nativo scritto in Rust: circa 30 MB di memoria, niente scheda video.

PalMix parla italiano e inglese: segue la lingua del sistema, oppure la scegli in fondo alla colonna dei comandi.

## Uso

1. Premi il pulsante di accensione e scegli il microfono fisico.
2. In Discord / gioco / OBS scegli `PalMixMic` come ingresso.
3. Per far sentire un video, avvialo e scegli il browser come app del PC.

- **Togli il rumore di fondo**: ventole, tastiera e fruscii spariscono, la voce resta. Agisce solo sul tuo
  microfono. *Leggero* va bene per i PC poco potenti; *Completo* toglie di più, ma usa circa 140 MB in più e
  aggiunge circa 35 ms di ritardo.
- **Cambia voce**: una voce alla volta (donna, demone, alieno…), più gli effetti che vuoi, che si sommano.
  *Intensità* li regola tutti insieme.
- **Senti la tua voce in cuffia**: ti ascolti come ti sentono gli altri. Se premi *Muta* ti senti solo tu,
  comodo per provare le voci.
- **Colore**: lo scegli in fondo ai comandi e vale anche sul telefono. Per qualsiasi colore, quattro disposizioni e tre
  aspetti dei suoni c'è un programma a parte, derivato da questo:
  [PalMix Temi](https://github.com/PalMath4213/PalMix-Themes). Cambia PalMix mentre lo guardi.
- **Aggiornamenti**: PalMix li cerca su GitHub all'avvio e ogni sei ore. Premi *Aggiorna e riavvia*: non serve
  reinstallare. Se cambia anche il resto, ti manda al pacchetto completo.
- **Myinstants**: tutti i suoni del sito. Cerchi o scorri, clicchi e il suono si scarica al momento,
  solo in memoria. Serve internet.
- **Forma d'onda**: sotto ogni suono vedi quanto è forte prima di farlo partire. Barre basse = piano, gialle = forte,
  rosse = fortissimo. Quelle di Myinstants si calcolano scaricando il suono una volta sola.
- **Preferiti**: i suoni con la stella, uguali su PC e telefono. I tasti **1–9** suonano i primi nove.
- **I miei suoni**: premi *Aggiungi file*. Su Windows puoi anche trascinarli nella finestra.
- Clicca un suono per avviarlo, cliccalo di nuovo per fermarlo. **Esc** li ferma tutti, **/** apre la ricerca.
- L'esclusione dell'app vale solo per il microfono virtuale: tu continui a sentirla.
- In Discord disattiva la soppressione del rumore (Krisp): scambia musica ed effetti per rumore. Usa quella
  di PalMix, che non tocca suoni e app.
- Non scegliere Discord come app del PC: gli altri sentirebbero la propria voce.
- Dopo un crash: `palmix --clean`, oppure riapri PalMix.

## Dal telefono

Premi il pulsante del telefono e inquadra il codice QR. Il link contiene un codice d'accesso, che
resta uguale ai riavvii. La connessione è HTTP non cifrato: usala solo sulla rete di casa.
Se il telefono non si collega, apri la porta fino al prossimo riavvio del firewall:

    sudo firewall-cmd --add-port=8000/tcp

## Collegare il browser a mano

La UI lo fa da sola. Per farlo da terminale:

    pw-link -o                                 # porte in uscita: cerca il browser
    pw-link "Firefox:output_FL" "PalMix:pc_L"  # passa da slider e "Muta YouTube"
    pw-link "Firefox:output_FR" "PalMix:pc_R"
    pw-link -d "Firefox:output_FL" "PalMix:pc_L"   # scollega
    pw-link -d "Firefox:output_FR" "PalMix:pc_R"

Per saltare il mixer usa `PalMixMic:input_FL` e `PalMixMic:input_FR` come destinazione.
I collegamenti fatti a mano si perdono quando il browser riapre il flusso audio.

## Struttura

    src/main.rs                 avvio
    src/engine.rs               mixer in tempo reale e soundboard
    src/effects.rs              effetti voce
    src/denoise.rs              rimozione del rumore, leggera e completa (libreria in lib/)
    src/decode.rs               lettura di MP3 e WAV
    src/online.rs               catalogo Myinstants
    src/look.rs                 colore e disposizione (il file che cambia anche PalMix Temi)
    src/waves.rs                forme d'onda e volume dei suoni
    src/core.rs, settings.rs    comandi e impostazioni
    src/ui.rs, ui/              finestra
    src/server.rs, static/      pagina per il telefono
    src/updates.rs              aggiornatore
    src/i18n.rs, en.rs          traduzioni (quelle della pagina in static/i18n.js)
    src/backend_linux.rs        audio su PipeWire
    src/backend_windows.rs      audio su Windows
    examples/                   programmi di prova per effetti e finestra
    packaging/build.sh          crea i pacchetti

Per compilarlo servono Rust e gli header di fontconfig (`fontconfig-devel`, `libfontconfig1-dev`):

    bash lib/fetch.sh linux
    PALMIX_BASE=. cargo run --release

Latenza su Linux: il blocco richiesto è di 256 campioni (5,3 ms). Se senti gracchiare:
`PIPEWIRE_LATENCY=512/48000 palmix`.

## Licenze

PalMix è distribuito con licenza [GPL-3.0](LICENSE). La rimozione del rumore è
[RNNoise](https://github.com/xiph/rnnoise) tramite [nnnoiseless](https://github.com/jneem/nnnoiseless) (BSD) e
[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) 0.5.6 (MIT/Apache), il font Geist è OFL. Le altre librerie sono
elencate con le loro licenze in `LICENSES-THIRD-PARTY.txt`, dentro i pacchetti.

PalMix non è affiliato a Myinstants, Discord, Voicemod, Krisp o VB-Audio. I suoni di Myinstants
appartengono ai rispettivi autori.
