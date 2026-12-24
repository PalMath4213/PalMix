const $ = id => document.getElementById(id);
const SLIDERS = ["mic_vol", "pc_vol", "sb_vol", "intensity"];
const TOGGLES = ["mic_muted", "pc_muted", "bypass"];
const CHECKS = ["monitor", "denoise", "hear", "auto_on"];
const SEARCH = { favs: "Cerca nei preferiti", online: "Cerca in tutto Myinstants", local: "Cerca nei miei suoni" };
const PALETTE = ["#ff6a5e", "#ffb53d", "#5fd38a", "#35c4d8", "#5b8cff", "#b07cff", "#ff74b8", "#b9d84a"];

let source = localStorage.source in SEARCH ? localStorage.source : "online"; // scheda aperta
let list = localStorage.list || ""; // elenco di Myinstants
let state = null;
let info = null;
let actionError = "";
const touched = {}; // cursori mossi da poco: lo stato del server non li deve sovrascrivere

// --- comunicazione col server ---------------------------------------------

async function api(path, body, method) {
  const json = body !== undefined && !(body instanceof Blob);
  const r = await fetch("/api/" + path, body === undefined ? {} : {
    method: method || "POST",
    headers: json ? { "Content-Type": "application/json" } : {},
    body: json ? JSON.stringify(body) : body,
  });
  const data = await r.json();
  if (!r.ok) throw new Error(typeof data.detail === "string" ? data.detail : T("Richiesta non valida"));
  return data;
}
const explain = e => e instanceof TypeError ? T("PalMix non risponde: è ancora aperto sul PC?") : e.message;

// Le richieste partono una alla volta, così ogni clic parte dallo stato aggiornato.
let queue = Promise.resolve();
const enqueue = job => (queue = queue.then(job, job));

// Azione dell'utente: applica lo stato restituito, o mostra l'errore.
// `path` e `body` possono essere funzioni, calcolate quando arriva il loro turno.
const value = v => typeof v === "function" ? v() : v;
const act = (path, body) => enqueue(async () => {
  try {
    const s = await api(value(path), value(body));
    actionError = "";
    render(s);
  } catch (e) {
    fail(e);
  }
});

function fail(e) { actionError = explain(e); showError(); }
function showError() {
  const text = actionError || state?.error || "";
  $("error").textContent = text;
  $("error").hidden = !text;
}

// --- stato -> pagina ---------------------------------------------------------

const percent = v => Math.min(100, Math.max(0, (1 + 20 * Math.log10(Math.max(v, 1e-4)) / 54) * 100));
$("leds").append(...Array.from({ length: 24 }, () => document.createElement("i")));

function showValue(id) {
  const input = $(id);
  input.style.setProperty("--v", input.value / input.max * 100 + "%");
  $(id + "_out").textContent = input.value + "%";
}

function render(s) {
  state = s;
  const c = s.settings;
  $("power").setAttribute("aria-pressed", s.on);
  $("power-label").textContent = s.on ? T("In onda") : T("Accendi il microfono");
  $("power").title = s.on ? T("Spegni il microfono virtuale") : "";
  if (s.on !== $("where").on) {
    $("where").on = s.on;
    const name = document.createElement("b");
    name.textContent = s.mic_name;
    $("where").replaceChildren(...s.on ? [T("In Discord, OBS o nel gioco scegli il microfono "), name] : [T("Spento: gli altri non sentono PalMix")]);
  }
  for (const id of SLIDERS) {
    if (Date.now() - (touched[id] || 0) > 1000) $(id).value = Math.round(c[id] * 100);
    showValue(id);
  }
  for (const id of TOGGLES) $(id).setAttribute("aria-pressed", c[id]);
  for (const id of CHECKS) $(id).checked = c[id];
  for (const b of document.querySelectorAll(".effects button")) b.setAttribute("aria-pressed", c.effects.includes(b.dataset.id));
  for (const strip of document.querySelectorAll(".strip")) {
    strip.querySelector(".fader").style.setProperty("--level", percent(s.levels[strip.dataset.level]) + "%");
  }
  const lit = Math.round(percent(s.levels.out) / 100 * 24);
  [...$("leds").children].forEach((led, i) => led.classList.toggle("on", i < lit));
  $("xruns").textContent = s.xruns > 5 ? T("{n} interruzioni", { n: s.xruns }) : "";
  const page = document.documentElement;
  page.toggleAttribute("data-tinted", !!s.theme.color);
  page.toggleAttribute("data-black", s.theme.black);
  if (s.theme.color) page.style.setProperty("--a", s.theme.color);
  page.style.setProperty("--s", s.theme.strength * 2);
  for (const b of $("themes").children) b.setAttribute("aria-pressed", b.dataset.color === s.theme.color);
  renderFavorites(c.favorites);
  for (const b of document.querySelectorAll(".sound")) {
    const p = s.playing[b.dataset.name];
    b.classList.toggle("playing", p !== undefined);
    b.classList.toggle("loading", s.loading.includes(b.dataset.name));
    b.style.setProperty("--p", p || 0);
  }
  $("hear-hint").hidden = !c.hear;
  $("hear-hint").textContent = s.on ? T("Usa le cuffie, con le casse fischia. Se premi Muta ti senti solo tu.") : T("Accendi il microfono per sentirti.");
  renderUpdate(s.update);
  renderNow(s);
  showError();
}

function renderUpdate(u) {
  if (!info?.local || !u.enabled) return;
  $("update").hidden = !u.version;
  $("update-text").textContent = u.error || (u.full
    ? T("È uscito PalMix {version}. Questa volta serve il pacchetto completo.", u)
    : T("È uscito PalMix {version}.", u));
  $("update-news").href = u.url;
  $("update-news").textContent = u.full ? T("Scarica") : T("Novità");
  $("update-go").hidden = u.full;
  $("update-go").disabled = u.busy || updating;
  $("update-go").textContent = u.busy || updating ? T("Aggiorno…") : T("Aggiorna e riavvia");
  $("version").textContent = "PalMix " + info.version + (u.version ? "" : u.error ? ". " + u.error : u.latest && asked ? ". " + T("È l'ultima versione.") : "");
}
let updating = false; // aggiornamento chiesto
let asked = false; // l'esito della ricerca interessa solo a chi l'ha chiesta

const titles = {}; // id -> titolo, per la barra dei suoni in corso
let shownNow = "";
function renderNow(s) {
  const names = [...new Set([...Object.keys(s.playing), ...s.loading])];
  $("now").hidden = !names.length;
  if (names.join("\n") === shownNow) return;
  shownNow = names.join("\n");
  $("now-list").replaceChildren(...names.map(name => {
    const b = document.createElement("button");
    b.textContent = titles[name] || name.split("/").pop().replace(/\.[^.]+$/, "");
    b.title = T("Ferma");
    b.onclick = () => act("stop", { name });
    return b;
  }));
}

// --- menu dei dispositivi -----------------------------------------------------

function fillSelect(el, options, selected) {
  if (document.activeElement === el) return; // non toccare un menu aperto
  if (selected && !options.some(o => o[0] === selected)) options.push([selected, T("{name} (non in uso ora)", { name: selected })]);
  el.replaceChildren(...options.map(([v, label]) => new Option(label, v, false, v === selected)));
}

async function loadDevices() {
  const d = await api("devices");
  const def = d.mics.find(m => m.id === d.default_mic);
  fillSelect($("mic"), [["", def ? T("Predefinito: {name}", { name: def.label }) : T("Predefinito")], ...d.mics.map(m => [m.id, m.label])], state.settings.mic);
  fillSelect($("app"), [["", T("Nessuna app")], ...d.apps.map(a => [a.id, a.label])], state.settings.app);
}

// --- pad ------------------------------------------------------------------------

// Un clic avvia, un altro clic mentre suona (o si carica) ferma.
const toggleSound = name => act(() => name in state.playing || state.loading.includes(name) ? "stop" : "play", { name });

function colorOf(id, color) {
  // i colori troppo scuri sparirebbero sul pannello
  if (color && [1, 3, 5].some(i => parseInt(color.slice(i, i + 2), 16) > 90)) return color;
  let h = 0;
  for (const ch of id) h = (h * 31 + ch.codePointAt(0)) >>> 0;
  return PALETTE[h % PALETTE.length];
}

function el(tag, className, text) {
  const e = document.createElement(tag);
  e.className = className || "";
  if (text !== undefined) e.textContent = text;
  return e;
}

// --- forma d'onda: si chiede quando il riquadro si vede, due alla volta ---

const waves = new Map(); // id -> { loud, bars }
const waveQueue = new Set();
let waveBusy = 0;
const waveSeen = new IntersectionObserver(entries => {
  for (const { target, isIntersecting } of entries) isIntersecting ? waveQueue.add(target) : waveQueue.delete(target);
  setTimeout(nextWave, 200); // scorrendo in fretta non si chiede niente
});
async function nextWave() {
  while (waveBusy < 2 && waveQueue.size) {
    const [target] = waveQueue;
    waveQueue.delete(target);
    if (!target.isConnected) continue;
    const id = target.parentNode.dataset.name;
    waveBusy++;
    try {
      if (!waves.has(id)) waves.set(id, await api("wave?name=" + encodeURIComponent(id)));
      drawWave(target, waves.get(id));
      waveSeen.unobserve(target);
    } catch { /* senza rete resta la linea piatta */ } finally {
      waveBusy--;
    }
  }
}
function drawWave(target, { loud, bars }) {
  if (!loud) return;
  const n = 32;
  const path = Array.from({ length: n }, (_, i) => {
    const h = Math.max(1.5, (bars[2 * i] + bars[2 * i + 1]) / 510 * 26);
    return `M${i * 4} ${13 - h / 2}h2.5v${h}h-2.5z`;
  }).join("");
  const svg = `<svg viewBox="0 0 126.5 26" preserveAspectRatio="none" aria-hidden="true"><path d="${path}"/></svg>`;
  target.dataset.loud = loud;
  target.innerHTML = svg + svg; // sotto tutta, sopra la parte già suonata
}

function soundTile({ id, title, color }) {
  titles[id] = title;
  const tile = el("div", "tile");
  const b = el("button", "sound");
  b.dataset.name = id;
  tile.style.setProperty("--c", colorOf(id, color));
  const wave = el("span", "wave");
  b.append(el("span", "push"), el("span", "title", title), wave);
  waveSeen.observe(wave);
  b.onclick = () => toggleSound(id);
  const star = el("button", "fav");
  star.dataset.id = id;
  star.setAttribute("aria-label", T("Preferito: {name}", { name: title }));
  star.onclick = () => act("favorite", () => ({ id, title, color: color || "", on: !isFavorite(id) }));
  paintStar(star);
  tile.append(b, star);
  return tile;
}

// --- preferiti: salvati da PalMix, quindi uguali su PC e telefono ---

const isFavorite = id => state.settings.favorites.some(f => f.id === id);

function paintStar(star) {
  const on = isFavorite(star.dataset.id);
  star.textContent = on ? "★" : "☆";
  star.setAttribute("aria-pressed", on);
  star.title = on ? T("Togli dai preferiti") : T("Aggiungi ai preferiti");
}

let shownFavorites = null;
function renderFavorites(favorites) {
  const now = JSON.stringify(favorites);
  if (now === shownFavorites) return;
  shownFavorites = now;
  $("favs").replaceChildren(...favorites.map((f, i) => {
    const tile = soundTile(f);
    if (i < 9) tile.append(el("kbd", "key", i + 1));
    return tile;
  }));
  document.querySelectorAll(".fav").forEach(paintStar);
  if (source === "favs") filterSounds();
}

// --- i miei suoni ---

// Confronto senza maiuscole né accenti; più parole in qualsiasi ordine.
const plain = s => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

function showEmpty(text) {
  $("empty").textContent = text;
  $("empty").hidden = !text;
}

function filterSounds() {
  if (source === "online") return;
  const words = plain($("search").value).split(/\s+/).filter(Boolean);
  const tiles = [...$(source === "favs" ? "favs" : "sounds").children];
  for (const t of tiles) {
    const name = plain(t.querySelector(".title").textContent);
    t.hidden = !words.every(w => name.includes(w));
  }
  if (tiles.some(t => !t.hidden)) showEmpty("");
  else if (tiles.length) showEmpty(T("Nessun suono con questo nome."));
  else if (source === "favs") showEmpty(T("Ancora nessun preferito. Premi ☆ su un suono e lo ritrovi qui. I primi nove si suonano anche con i tasti da 1 a 9."));
  else showEmpty(T("Qui vanno i tuoi file .mp3 e .wav. Premi Aggiungi file, oppure trascinali in questa finestra."));
}

async function loadSounds() {
  const names = await api("sounds");
  $("sounds").replaceChildren(...names.map(id => soundTile({ id, title: id.replace(/\.[^.]+$/, "") })));
  filterSounds();
}

async function addFiles(files) {
  const problems = [];
  for (const f of files) {
    try {
      await api("sounds/" + encodeURIComponent(f.name), f, "PUT");
    } catch (e) {
      problems.push(explain(e));
    }
  }
  actionError = problems.join(". ");
  await loadSounds().catch(fail);
  showError();
  if (source !== "local" && problems.length < files.length) $("tab-local").click();
}
$("add").onclick = () => $("files").click();
$("files").onchange = e => { addFiles([...e.target.files]); e.target.value = ""; };
$("folder").onclick = () => act("sounds/folder", {});
$("rescan").onclick = () => loadSounds().catch(fail);

const hasFiles = e => e.dataTransfer?.types.includes("Files");
addEventListener("dragover", e => { if (hasFiles(e)) { e.preventDefault(); $("drop").hidden = false; } });
addEventListener("dragleave", e => { if (!e.relatedTarget) $("drop").hidden = true; });
addEventListener("drop", e => { if (hasFiles(e)) { e.preventDefault(); $("drop").hidden = true; addFiles([...e.dataTransfer.files]); } });

// --- Myinstants: si carica una pagina alla volta, scorrendo ---

const online = { page: 0, run: 0, busy: false, seen: new Set(), items: [], tiles: new Map() };

// Nella pagina ci sono solo i riquadri vicini a quelli visibili: gli altri li sostituisce uno
// spazio vuoto della stessa altezza. Scorrendo a lungo, altrimenti, la memoria crescerebbe senza fine.
function showOnlineTiles() {
  if (source !== "online") return;
  const grid = $("online"), { items, tiles } = online;
  if (!items.length) { tiles.clear(); grid.replaceChildren(); grid.style.padding = ""; return; }
  if (!grid.firstChild) grid.append(tileOf(items[0]));
  const box = grid.firstChild.getBoundingClientRect(), style = getComputedStyle(grid);
  if (!box.height) return; // sezione nascosta
  const columns = style.gridTemplateColumns.split(" ").length, row = box.height + parseFloat(style.rowGap);
  const rows = Math.ceil(items.length / columns), top = grid.getBoundingClientRect().top;
  const last = Math.max(1, Math.min(rows, Math.ceil((innerHeight - top) / row) + 4));
  const first = Math.max(0, Math.min(last - 1, Math.floor(-top / row) - 4));
  const wanted = items.slice(first * columns, last * columns);
  const now = new Set(wanted.map(i => i.id));
  for (const [id, tile] of tiles) if (!now.has(id)) { tile.remove(); tiles.delete(id); }
  wanted.forEach((item, i) => {
    const tile = tileOf(item);
    if (grid.children[i] !== tile) grid.insertBefore(tile, grid.children[i] || null);
  });
  grid.style.padding = `${first * row}px 0 ${(rows - last) * row}px`;
}
function tileOf(item) {
  if (!online.tiles.has(item.id)) online.tiles.set(item.id, soundTile(item));
  return online.tiles.get(item.id);
}
addEventListener("scroll", showOnlineTiles, { passive: true }); // il browser lo manda al massimo una volta per fotogramma
addEventListener("resize", showOnlineTiles);

async function loadOnline(restart) {
  if (restart) {
    Object.assign(online, { page: 0, busy: false, seen: new Set(), items: [] });
    online.run++; // le risposte alla ricerca precedente vanno ignorate
    showOnlineTiles();
    showEmpty("");
  }
  if (online.busy || source !== "online") return;
  online.busy = true;
  const run = online.run;
  $("more").hidden = false;
  $("more").disabled = true;
  $("more").textContent = T("Carico…");
  try {
    const q = new URLSearchParams({ q: $("search").value.trim(), which: list, page: online.page + 1 });
    const items = await api("online?" + q);
    if (run !== online.run) return;
    online.page++;
    online.items.push(...items.filter(i => !online.seen.has(i.id) && online.seen.add(i.id)));
    showOnlineTiles();
    if (source === "online") {
      $("more").hidden = !items.length;
      showEmpty(online.seen.size ? "" : T("Myinstants non ha suoni con questo nome."));
    }
    $("more").textContent = T("Carica altri");
    observer.unobserve($("more")); // riosservarlo fa ripartire il controllo se è ancora visibile
    observer.observe($("more"));
  } catch (e) {
    if (run !== online.run) return;
    observer.unobserve($("more")); // niente tentativi a raffica: si riprova col clic
    $("more").textContent = T("{error}. Riprova", { error: explain(e) });
  } finally {
    if (run === online.run) {
      online.busy = false;
      $("more").disabled = false;
    }
  }
}
const observer = new IntersectionObserver(es => es.some(e => e.isIntersecting) && loadOnline(), { rootMargin: "300px" });
$("more").onclick = () => loadOnline();

function showLists() {
  const searching = !!$("search").value.trim(); // la ricerca vale su tutto il sito
  for (const b of $("lists").children) b.setAttribute("aria-pressed", !searching && b.dataset.id === list);
}

function showSource() {
  for (const s in SEARCH) $("tab-" + s).setAttribute("aria-pressed", s === source);
  $("favs").hidden = source !== "favs";
  $("online").hidden = $("lists").hidden = source !== "online";
  $("sounds").hidden = $("local-tools").hidden = source !== "local";
  $("search").placeholder = T(SEARCH[source]);
  showLists();
  if (source === "online") loadOnline(true);
  else { $("more").hidden = true; filterSounds(); }
}
for (const s in SEARCH) {
  $("tab-" + s).onclick = () => {
    if (source === s) return;
    source = localStorage.source = s;
    scrollTo(0, 0);
    showSource();
  };
}
let searchTimer;
$("search").oninput = () => {
  clearTimeout(searchTimer);
  if (source === "online") searchTimer = setTimeout(showSource, 350);
  else filterSounds();
};

// --- comandi --------------------------------------------------------------------

for (const id of SLIDERS) {
  let timer;
  $(id).oninput = () => {
    touched[id] = Date.now();
    showValue(id);
    clearTimeout(timer);
    timer = setTimeout(() => act("settings", { [id]: $(id).value / 100 }), 40);
  };
}
for (const id of TOGGLES) $(id).onclick = () => act("settings", () => ({ [id]: !state.settings[id] }));
for (const id of CHECKS) $(id).onchange = e => act("settings", { [id]: e.target.checked });
for (const id of ["mic", "app"]) $(id).onchange = e => { act("settings", { [id]: e.target.value }); e.target.blur(); };
$("lang").onchange = async e => {
  try { await api("settings", { lang: e.target.value }); location.reload(); } catch (err) { fail(err); }
};
$("check-update").onclick = async () => {
  asked = true;
  $("check-update").disabled = true;
  await act("update/check", {});
  $("check-update").disabled = false;
};
$("update-go").onclick = async () => {
  updating = true;
  renderUpdate(state.update);
  await act("update", {});
  if (state.update.error || actionError) updating = false; // altrimenti PalMix si sta riavviando
};
$("stop").onclick = () => act("stop", {});
$("power").onclick = async () => {
  $("power").disabled = true;
  await act("power", () => ({ on: !state.on }));
  $("power").disabled = false;
};

// tastiera: 1-9 preferiti, Esc ferma tutto, / cerca
addEventListener("keydown", e => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.repeat || !state || $("phone-dialog").open) return;
  if (e.key === "Escape") return act("stop", {});
  if (e.target.matches("input:not([type=range], [type=checkbox]), select")) return;
  if (e.key === "/") { e.preventDefault(); $("search").focus(); }
  const f = /^[1-9]$/.test(e.key) && state.settings.favorites[e.key - 1];
  if (f) toggleSound(f.id);
});

function showView(view) {
  document.body.dataset.view = view;
  for (const b of document.querySelectorAll(".views button")) b.setAttribute("aria-pressed", b.dataset.go === view);
}
for (const b of document.querySelectorAll(".views button")) b.onclick = () => { showView(b.dataset.go); scrollTo(0, 0); showOnlineTiles(); };
showView("board");

// --- telefono -------------------------------------------------------------------

function renderPhone(p) {
  $("lan").checked = p.on;
  $("qr").innerHTML = p.qr; // SVG generato da PalMix
  $("phone-text").textContent = p.error || (p.url
    ? T("Inquadra il codice col telefono, collegato alla stessa rete. Vale come chiave: non condividerlo.")
    : T("Attiva l'accesso per vedere il codice da inquadrare. Usalo solo su reti di cui ti fidi."));
}
$("phone").onclick = async () => {
  try { renderPhone(await api("phone")); $("phone-dialog").showModal(); } catch (e) { fail(e); }
};
$("lan").onchange = async e => {
  try { renderPhone(await api("phone", { on: e.target.checked })); } catch (err) { $("phone-text").textContent = explain(err); }
};

// --- avvio ----------------------------------------------------------------------

async function start(s) {
  state = s;
  info = await api("info");
  if (info.lang !== lang) setLanguage(info.lang);
  $("lang").value = s.settings.lang;
  $("themes").replaceChildren(...info.themes.map(([name, color]) => {
    const b = document.createElement("button");
    b.dataset.color = color;
    b.title = name;
    b.setAttribute("aria-label", name);
    b.style.setProperty("--t", color || "#747882");
    b.onclick = () => act("theme", { color });
    return b;
  }));
  $("about").hidden = !info.local || !s.update.enabled;
  $("phone").hidden = $("folder").hidden = !info.local;
  if (info.setup) {
    $("setup-text").textContent = info.setup.text;
    $("setup-link").href = info.setup.url;
    $("setup").hidden = false;
  }
  const chips = names => Object.entries(names).map(([id, label]) => {
    const b = document.createElement("button");
    b.dataset.id = id;
    b.innerHTML = `<svg><use href="#i-${id}"/></svg>`;
    b.append(label);
    b.onclick = () => act("settings", () => {
      const on = state.settings.effects;
      if (on.includes(id)) return { effects: on.filter(e => e !== id) };
      // una voce prende il posto dell'altra, gli effetti si sommano
      return { effects: [...on.filter(e => !(id in info.voices && e in info.voices)), id] };
    });
    return b;
  });
  $("voices").replaceChildren(...chips(info.voices));
  $("effects").replaceChildren(...chips(info.effects));
  if (!(list in info.lists)) list = lang === "it" ? "it" : "us";
  $("lists").replaceChildren(...Object.entries(info.lists).map(([id, label]) => {
    const b = document.createElement("button");
    b.dataset.id = id;
    b.textContent = label;
    b.onclick = () => { list = localStorage.list = id; $("search").value = ""; showLists(); scrollTo(0, 0); loadOnline(true); };
    return b;
  }));
  await loadSounds();
  showSource();
}

let ready = false;
let offline = false;
async function refresh() {
  if (document.hidden) return;
  try {
    const s = await api("state");
    if (!ready) await start(s);
    render(s);
    if (!ready) { ready = true; loadDevices().catch(() => {}); }
    if (offline) { offline = false; actionError = ""; showError(); }
  } catch (e) {
    offline = true;
    fail(e);
    $("power-label").textContent = T("Non collegato");
  }
}
const poll = () => enqueue(refresh).finally(() => setTimeout(poll, 200));
poll();
setInterval(() => ready && !document.hidden && loadDevices().catch(() => {}), 4000);
