// I testi nel codice sono in italiano e fanno da chiave per la traduzione.
const EN = {
  "Connessione…": "Connecting…", "Usa il telefono": "Use your phone", "Mixer": "Mixer",
  "Microfono": "Microphone", "Muta": "Mute", "Muta microfono": "Mute microphone", "Quale microfono": "Which microphone",
  "Togli il rumore di fondo": "Remove background noise",
  "Audio del PC": "PC audio", "Muta audio del PC": "Mute PC audio", "Quale app trasmettere": "Which app to share",
  "Suoni": "Sounds", "Sentili anche in cuffia": "Hear them in your headphones too",
  "Quello che sentono gli altri": "What others hear", "Solo la mia voce": "Only my voice",
  "Cambia voce": "Voice changer", "Effetti": "Effects", "puoi sommarli": "mix as many as you like", "Intensità": "Intensity",
  "Accendi il microfono all'avvio di PalMix": "Turn on the microphone when PalMix starts",
  "Lingua": "Language", "Colore": "Color", "Come il sistema": "Same as system",
  "Scarica VB-CABLE": "Download VB-CABLE", "Cerca un suono": "Search for a sound",
  "Preferiti": "Favorites", "I miei suoni": "My sounds", "Elenchi di Myinstants": "Myinstants lists",
  "Aggiungi file": "Add files", "Apri cartella": "Open folder", "Aggiorna": "Refresh",
  "Carica altri": "Load more", "Carico…": "Loading…", "Ferma tutto": "Stop all", "Ferma": "Stop",
  "Sezioni": "Sections", "Voce": "Voice",
  "Usa il telefono come soundboard": "Use your phone as a soundboard",
  "Permetti l'accesso dalla rete di casa": "Allow access from your home network", "Chiudi": "Close",
  "Lascia qui i file .mp3 o .wav": "Drop your .mp3 or .wav files here",
  "Cerca nei preferiti": "Search your favorites", "Cerca in tutto Myinstants": "Search all of Myinstants",
  "Cerca nei miei suoni": "Search my sounds",
  "Richiesta non valida": "Invalid request",
  "PalMix non risponde: è ancora aperto sul PC?": "PalMix isn't responding: is it still open on your PC?",
  "In onda": "On air", "Accendi il microfono": "Turn on mic",
  "Spegni il microfono virtuale": "Turn off the virtual microphone",
  "In Discord, OBS o nel gioco scegli il microfono ": "In Discord, OBS or your game, choose the microphone ",
  "Spento: gli altri non sentono PalMix": "Off: others can't hear PalMix",
  "{n} interruzioni": "{n} dropouts", "{name} (non in uso ora)": "{name} (not in use now)",
  "Predefinito: {name}": "Default: {name}", "Predefinito": "Default", "Nessuna app": "No app",
  "Preferito: {name}": "Favorite: {name}",
  "Togli dai preferiti": "Remove from favorites", "Aggiungi ai preferiti": "Add to favorites",
  "Nessun suono con questo nome.": "No sounds with this name.",
  "Ancora nessun preferito. Premi ☆ su un suono e lo ritrovi qui. I primi nove si suonano anche con i tasti da 1 a 9.":
    "No favorites yet. Press ☆ on a sound to keep it here. You can also play the first nine with keys 1 to 9.",
  "Qui vanno i tuoi file .mp3 e .wav. Premi Aggiungi file, oppure trascinali in questa finestra.":
    "Your .mp3 and .wav files go here. Press Add files, or drag them into this window.",
  "Myinstants non ha suoni con questo nome.": "Myinstants has no sounds with this name.",
  "{error}. Riprova": "{error}. Try again",
  "Inquadra il codice col telefono, collegato alla stessa rete. Vale come chiave: non condividerlo.":
    "Scan the code with your phone, connected to the same network. It works as a key: don't share it.",
  "Attiva l'accesso per vedere il codice da inquadrare. Usalo solo su reti di cui ti fidi.":
    "Turn on access to see the code to scan. Use it only on networks you trust.",
  "Non collegato": "Not connected",
  "Senti la tua voce in cuffia": "Hear your voice in your headphones",
  "Usa le cuffie, con le casse fischia. Se premi Muta ti senti solo tu.":
    "Use headphones: speakers cause feedback. Press Mute and only you hear it.",
  "Accendi il microfono per sentirti.": "Turn on the mic to hear yourself.",
  "Cerca aggiornamenti": "Check for updates", "Novità": "What's new", "Scarica": "Download",
  "Aggiorna e riavvia": "Update and restart", "Aggiorno…": "Updating…",
  "È uscito PalMix {version}.": "PalMix {version} is out.",
  "È uscito PalMix {version}. Questa volta serve il pacchetto completo.":
    "PalMix {version} is out. This time you need the full package.",
  "È l'ultima versione.": "It's the latest version.",
};

// L'ultima lingua usata evita di mostrare per un attimo quella sbagliata; poi decide PalMix.
let lang = localStorage.lang || (navigator.language.startsWith("it") ? "it" : "en");

const T = (text, values = {}) =>
  (lang === "it" ? text : EN[text] ?? text).replace(/\{(\w+)\}/g, (all, key) => values[key] ?? all);

// Testi fissi della pagina: si traducono sul posto, ricordando l'originale.
const fixed = [];
{
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode, text = node.data.trim();
    if (text && !node.parentElement.closest("script")) fixed.push(() => { node.data = T(text) + (/\s$/.test(node.raw ??= node.data) ? " " : ""); });
  }
  for (const e of document.querySelectorAll("[title], [aria-label]")) {
    for (const name of ["title", "aria-label"]) {
      const text = e.getAttribute(name);
      if (text) fixed.push(() => e.setAttribute(name, T(text)));
    }
  }
}
function setLanguage(code) {
  lang = localStorage.lang = code;
  document.documentElement.lang = code;
  for (const translate of fixed) translate();
}
setLanguage(lang);
