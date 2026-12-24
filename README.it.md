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
| Bazzite, Fedora Atomic, qualsiasi Linux con Flatpak | `PalMix-1.8.0.flatpak` | `flatpak install --user PalMix-1.8.0.flatpak` |
| Debian, Ubuntu, Mint | `palmix_1.8.0_amd64.deb` | `sudo apt install ./palmix_1.8.0_amd64.deb` |
| Qualsiasi Linux con PipeWire | `PalMix-1.8.0-linux-x86_64.zip` | estrai, poi `bash install.sh` (`--remove` per togliere) |
| Windows 10/11 | `PalMix-1.8.0-setup.exe` | doppio clic |

Su Windows il microfono virtuale lo fornisce [VB-CABLE](https://vb-audio.com/Cable/), un driver
gratuito da installare a parte. In Discord scegli `CABLE Output` come ingresso. L'installer non è
firmato, quindi SmartScreen può mostrare un avviso.

Usa una sola copia di PalMix alla volta. Con i pacchetti, suoni e impostazioni stanno nella tua
cartella utente: il pulsante **Apri cartella** la mostra.

PalMix si apre in una finestra sua. Con la X scegli se chiuderlo, spegnendo anche il microfono virtuale,
o lasciarlo in sottofondo: resta acceso e comandabile dal telefono, e torna aprendolo dal menu.
Dal browser del PC non si può usare: risponde solo alla sua finestra (e al
telefono, se lo colleghi). Serve WebKitGTK 6 su Linux, WebView2 su Windows.

Per usarlo direttamente da questa cartella, senza installare: `bash run.sh`.
Se un aggiornamento di Bazzite cambia versione di Python, cancella `.venv` e rilancia `run.sh`.

PalMix parla italiano e inglese: segue la lingua del sistema, oppure la scegli in fondo alla colonna dei comandi.

## Uso

1. Premi il pulsante di accensione e scegli il microfono fisico.
2. In Discord / gioco / OBS scegli `PalMixMic` come ingresso.
3. Per far sentire un video, avvialo e scegli il browser come app del PC.

- **Togli il rumore di fondo**: ventole, tastiera e fruscii spariscono, la voce resta. Agisce solo sul tuo
  microfono e aggiunge circa 35 ms di ritardo.
- **Cambia voce**: una voce alla volta (donna, demone, alieno…), più gli effetti che vuoi, che si sommano.
  *Intensità* li regola tutti insieme.
- **Senti la tua voce in cuffia**: ti ascolti come ti sentono gli altri. Se premi *Muta* ti senti solo tu,
  comodo per provare le voci.
- **Aggiornamenti**: PalMix li cerca su GitHub all'avvio e ogni sei ore. Premi *Aggiorna e riavvia*: scarica
  meno di 1 MB, senza reinstallare. Se cambiano anche le librerie, ti manda al pacchetto completo.
- **Myinstants**: tutti i suoni del sito. Cerchi o scorri, clicchi e il suono si scarica al momento,
  solo in memoria. Serve internet.
- **Preferiti**: i suoni con la stella, uguali su PC e telefono. I tasti **1–9** suonano i primi nove.
- **I miei suoni**: trascina qui i file audio, oppure copiali nella cartella `sounds/`.
- Clicca un suono per avviarlo, cliccalo di nuovo per fermarlo. **Esc** li ferma tutti, **/** apre la ricerca.
- L'esclusione dell'app vale solo per il microfono virtuale: tu continui a sentirla.
- In Discord disattiva la soppressione del rumore (Krisp): scambia musica ed effetti per rumore. Usa quella
  di PalMix, che non tocca suoni e app.
- Non scegliere Discord come app del PC: gli altri sentirebbero la propria voce.
- Dopo un crash: `bash run.sh clean`, oppure riapri PalMix.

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

    run.sh                      avvio dalla cartella, pulizia
    palmix/engine.py            mixer in tempo reale e soundboard
    palmix/effects.py           effetti voce
    palmix/denoise.py           rimozione del rumore (libreria in lib/)
    palmix/online.py            catalogo Myinstants
    palmix/server.py            API e impostazioni
    palmix/window*.py           finestra dell'app, in un processo separato
    palmix/__init__.py          versione, scelta tra codice installato e aggiornamento
    palmix/updates.py           aggiornatore
    palmix/i18n.py              traduzioni (quelle della pagina in static/i18n.js)
    palmix/paths.py             dove stanno suoni e impostazioni
    palmix/backend_linux.py     audio su PipeWire (con pipewire.py)
    palmix/backend_windows.py   audio su Windows (con ring.py)
    static/                     interfaccia web
    sounds/                     i tuoi suoni
    packaging/build.sh          crea i pacchetti

Latenza su Linux: il blocco richiesto è di 256 campioni (5,3 ms). Se senti gracchiare:
`PIPEWIRE_LATENCY=512/48000 bash run.sh`.

## Licenze

PalMix è distribuito con licenza [GPL-3.0](LICENSE), richiesta da pedalboard. La rimozione del rumore è
[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet) 0.5.6 (MIT/Apache), il font Geist è OFL. I pacchetti
includono Python e le librerie di `requirements.txt`, ognuna con la sua licenza.

PalMix non è affiliato a Myinstants, Discord, Voicemod, Krisp o VB-Audio. I suoni di Myinstants
appartengono ai rispettivi autori.
