"""Lingua dell'app. I testi nel codice sono in italiano e fanno da chiave per la traduzione."""
import os
import sys

EN = {
    # voci ed effetti
    "Voce acuta": "High pitch", "Voce grave": "Low pitch", "Donna": "Female", "Uomo": "Male", "Bambino": "Kid",
    "Scoiattolo": "Chipmunk", "Gigante": "Giant", "Demone": "Demon", "Alieno": "Alien", "Androide": "Android",
    "Fantasma": "Ghost", "Sussurro": "Whisper", "Ubriaco": "Drunk", "Cloni": "Clones",
    "Distorsione": "Distortion", "8 bit": "8-bit", "Bass boost": "Bass boost", "Robot": "Robot", "Telefono": "Phone call",
    "Megafono": "Megaphone", "Sott'acqua": "Underwater", "Coro": "Chorus", "Ventilatore": "Fan",
    "Eco": "Echo", "Riverbero": "Reverb", "Stadio": "Stadium",
    # elenchi di Myinstants
    "Popolari in Italia": "Popular in Italy", "Popolari negli USA": "Popular in the US",
    "Migliori di sempre": "Best of all time", "Appena aggiunti": "Just added", "Meme": "Memes",
    "Reazioni": "Reactions", "Effetti sonori": "Sound effects", "Giochi": "Games", "Anime e manga": "Anime & manga",
    "Film": "Movies", "Televisione": "TV", "Musica": "Music", "Scherzi": "Pranks", "Sport": "Sports",
    "TikTok": "TikTok", "Virali": "Viral", "Audio WhatsApp": "WhatsApp audio",
    # messaggi
    "Myinstants rimanda a un altro sito": "Myinstants redirects to another site",
    "Myinstants non è raggiungibile": "Can't reach Myinstants",
    "File troppo grande": "File too large",
    "Myinstants ha risposto con errore {code}": "Myinstants replied with error {code}",
    "Suono non disponibile (errore {code})": "Sound not available (error {code})",
    "Antirumore non disponibile: serve l'audio a 48 kHz, il tuo è a {rate} Hz":
        "Noise removal not available: it needs 48 kHz audio, yours is {rate} Hz",
    "Antirumore non disponibile: {e}": "Noise removal not available: {e}",
    "DeepFilterNet non si avvia": "DeepFilterNet doesn't start",
    "suono più lungo di 10 minuti": "sound longer than 10 minutes",
    "Prima crea il microfono virtuale": "Turn on the microphone first",
    "Non riesco a leggere {name}: {e}": "Can't read {name}: {e}",
    "Si possono aggiungere solo file .mp3 e .wav": "Only .mp3 and .wav files can be added",
    "{name} non è un file audio leggibile": "{name} is not a readable audio file",
    "{name} dura più di 10 minuti": "{name} is longer than 10 minutes",
    "Errore audio: {e}": "Audio error: {e}",
    "Manca il supporto JACK di PipeWire (pacchetto pipewire-jack)":
        "PipeWire's JACK support is missing (pipewire-jack package)",
    "PipeWire ha chiuso il mixer: {reason}": "PipeWire closed the mixer: {reason}",
    "PipeWire non ha collegato il mixer a PalMixMic": "PipeWire didn't connect the mixer to PalMixMic",
    "Per creare il microfono virtuale su Windows serve VB-CABLE, un driver audio gratuito. "
    "Installalo, riavvia il PC e riapri PalMix.":
        "On Windows the virtual microphone needs VB-CABLE, a free audio driver. "
        "Install it, restart your PC and open PalMix again.",
    "Questa versione di Windows non permette di catturare una singola app":
        "This version of Windows can't capture a single app",
    "Non riesco ad aprire il microfono: controlla che Windows permetta "
    "alle app desktop di usarlo (Impostazioni > Privacy > Microfono)":
        "Can't open the microphone: check that Windows lets desktop apps use it (Settings > Privacy > Microphone)",
    "Windows ha chiuso il dispositivo audio": "Windows closed the audio device",
    "Non riesco a catturare {wanted}: {e}": "Can't capture {wanted}: {e}",
    "Il PC non è collegato a una rete": "This PC is not connected to a network",
    "Accesso dal telefono non disponibile: {e}": "Phone access not available: {e}",
    "Microfono virtuale: {e}": "Virtual microphone: {e}",
    "Non riesco a cercare aggiornamenti: controlla internet e riprova.":
        "Can't check for updates: check your internet connection and try again.",
    "Aggiornamento non riuscito: {e}": "Update failed: {e}",
    "il file scaricato è rovinato": "the downloaded file is damaged",
    "Origine non ammessa": "Origin not allowed",
    "Inquadra il codice QR mostrato da PalMix sul PC": "Scan the QR code shown by PalMix on your PC",
    "PalMix si usa dalla sua finestra, non dal browser.": "Use PalMix from its own window, not from the browser.",
    "Si può fare solo dal PC": "This can only be done on the PC",
    "{name} supera i 40 MB": "{name} is larger than 40 MB",
    "Elenco sconosciuto": "Unknown list",
    "Effetto sconosciuto": "Unknown effect",
    "Si può usare una sola voce alla volta": "Only one voice at a time",
    "Suono non trovato: forse è stato tolto dalla cartella":
        "Sound not found: it may have been removed from the folder",
    "Collega il telefono con il codice QR": "Connect your phone with the QR code",
    "Scrivere l'indirizzo a mano non basta: il codice QR contiene la chiave d'accesso.":
        "Typing the address isn't enough: the QR code contains the access key.",
    "Sul PC, in PalMix, premi il pulsante del telefono in alto.":
        "On your PC, in PalMix, press the phone button at the top.",
    "Inquadra il codice QR con la fotocamera.": "Scan the QR code with your camera.",
    "Basta farlo una volta per ogni browser.": "You only need to do this once per browser.",
    # terminale
    "Mixer, effetti voce e soundboard per il microfono": "Voice changer, noise removal and soundboard for your microphone",
    "attiva l'accesso dal telefono": "turn on phone access",
    "porta (predefinita: 8000, o la prima libera)": "port (default: 8000, or the first free one)",
    "PalMix è già aperto": "PalMix is already open",
    "Nessuna porta libera per PalMix": "No free port for PalMix",
    "PalMix è aperto nella sua finestra": "PalMix is open in its own window",
    "Dal telefono": "From your phone",
    "Ctrl+C per uscire (rimuove il microfono virtuale)": "Ctrl+C to quit (removes the virtual microphone)",
    # finestra
    "La finestra si è chiusa per un errore: la riapro.": "The window closed because of an error: opening it again.",
    "La finestra di PalMix non si può aprire. ": "PalMix can't open its window. ",
    "Installa WebView2 Runtime dal sito di Microsoft e riprova.":
        "Install the WebView2 Runtime from Microsoft's website and try again.",
    "Installa WebKitGTK 6 (webkitgtk6.0, oppure gir1.2-webkit-6.0) e riprova.":
        "Install WebKitGTK 6 (webkitgtk6.0 or gir1.2-webkit-6.0) and try again.",
}


def _system_language() -> str:
    if sys.platform == "win32":
        import ctypes
        return "it" if ctypes.windll.kernel32.GetUserDefaultUILanguage() & 0x3FF == 0x10 else "en"
    code = next((v for k in ("LC_ALL", "LC_MESSAGES", "LANG") if (v := os.environ.get(k))), "")
    return "it" if code.lower().startswith("it") else "en"


SYSTEM = _system_language()
_language = SYSTEM


def set_language(choice: str):
    """`choice`: "it", "en" oppure vuoto per seguire il sistema."""
    global _language
    _language = choice or SYSTEM


def language() -> str:
    return _language


def t(text: str, **values) -> str:
    if _language != "it":
        text = EN.get(text, text)
    return text.format(**values) if values else text
