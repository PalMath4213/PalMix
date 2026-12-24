"""API HTTP, pagina web e avvio dell'app."""
import argparse
import hmac
import io
import json
import os
import secrets
import socket
import subprocess
import sys
import threading
import time
import urllib.request
from contextlib import asynccontextmanager
from typing import Literal
from urllib.parse import urlsplit

import segno
import uvicorn
from fastapi import FastAPI, HTTPException, Query, Request
from fastapi.responses import HTMLResponse, JSONResponse, PlainTextResponse, RedirectResponse
from fastapi.staticfiles import StaticFiles
from pydantic import BaseModel, Field

from . import __version__, online, updates, window
from .effects import EFFECTS, VOICES
from .i18n import language, set_language, t
from .engine import Engine
from . import WINDOWS
from .paths import CONFIG, SOUNDS, STATIC

if WINDOWS:
    from .backend_windows import Backend
else:
    from .backend_linux import Backend

MAX_UPLOAD = 40_000_000

DEFAULTS = {
    "mic": "",  # vuoto = microfono predefinito di sistema
    "app": "",  # vuoto = nessuna app
    "mic_vol": 1.0, "pc_vol": 0.5, "sb_vol": 0.7,
    "mic_muted": False, "pc_muted": False, "bypass": False, "monitor": False,
    "denoise": False,
    "hear": False,  # la propria voce in cuffia
    "effects": [], "intensity": 0.5,
    "favorites": [],  # [{id, title, color}], sia locali sia Myinstants
    "auto_on": False,  # accende il microfono virtuale all'avvio
    "lan": False,
    "lang": "",  # vuoto = come il sistema
    "token": "",
}


class Settings(BaseModel):
    """Modifica parziale: si inviano solo i campi da cambiare."""
    mic: str | None = None
    app: str | None = None
    mic_vol: float | None = Field(None, ge=0, le=2)
    pc_vol: float | None = Field(None, ge=0, le=2)
    sb_vol: float | None = Field(None, ge=0, le=2)
    mic_muted: bool | None = None
    pc_muted: bool | None = None
    bypass: bool | None = None
    monitor: bool | None = None
    denoise: bool | None = None
    hear: bool | None = None
    effects: list[str] | None = None
    intensity: float | None = Field(None, ge=0, le=1)
    auto_on: bool | None = None
    lang: Literal["", "it", "en"] | None = None


class Switch(BaseModel):
    on: bool


class Play(BaseModel):
    name: str


class Favorite(BaseModel):
    id: str = Field(min_length=1, max_length=500)
    title: str = Field(max_length=300)
    color: str = Field("", pattern=r"^(#[0-9a-fA-F]{6})?$")
    on: bool


class Stop(BaseModel):
    name: str | None = None  # assente = tutti


def load_settings() -> dict:
    s = dict(DEFAULTS)
    try:
        s.update({k: v for k, v in json.loads(CONFIG.read_text("utf-8")).items() if k in DEFAULTS})
    except (OSError, ValueError):
        pass
    s["bypass"] = s["mic_muted"] = s["hear"] = False  # riaprendo l'app non ci si ritrova muti né con l'eco
    s["token"] = s["token"] or secrets.token_urlsafe(9)
    return s


settings = load_settings()
set_language(settings["lang"])
engine = Engine(SOUNDS, settings, Backend())
updater = updates.Updater()
restart = False  # dopo un aggiornamento: uscire e ripartire
save_lock = threading.Lock()


def save_settings():
    with save_lock:
        CONFIG.parent.mkdir(parents=True, exist_ok=True)
        tmp = CONFIG.with_suffix(".tmp")
        tmp.write_text(json.dumps(settings, indent=2, ensure_ascii=False), "utf-8")
        tmp.chmod(0o600)  # contiene il codice di accesso dalla LAN
        tmp.replace(CONFIG)


# --- accesso dal telefono -----------------------------------------------------

def lan_ip() -> str | None:
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        try:
            s.connect(("192.0.2.1", 9))  # UDP: non invia nulla, sceglie solo l'interfaccia
            ip = s.getsockname()[0]
            return None if ip.startswith("127.") else ip
        except OSError:
            return None


class Lan:
    """Secondo server, sull'indirizzo di rete, acceso solo quando serve."""

    def __init__(self):
        self.server = None
        self.ip = None
        self.error = ""
        self.lock = threading.Lock()

    def sync(self, port: int):
        with self.lock:
            ip = lan_ip() if settings["lan"] else None
            alive = self.server and self.thread.is_alive()
            if ip == self.ip and (alive or not ip):
                self.error = t("Il PC non è collegato a una rete") if settings["lan"] and not ip else ""
                return
            if self.server:
                self.server.should_exit = True
                self.thread.join(5)
            self.server, self.ip = None, None
            if not ip:
                return
            try:
                sock = socket.create_server((ip, port))
            except OSError as e:
                self.error = t("Accesso dal telefono non disponibile: {e}", e=e.strerror)
                return
            self.server = uvicorn.Server(uvicorn.Config(
                app, lifespan="off", log_level="warning", access_log=False, timeout_graceful_shutdown=2))
            self.thread = threading.Thread(target=self.server.run, kwargs={"sockets": [sock]}, daemon=True)
            self.thread.start()
            self.ip, self.error = ip, ""

    def url(self) -> str:
        return f"http://{self.ip}:{main_port}/?k={settings['token']}" if self.ip else ""

    def stop(self):
        if self.server:
            self.server.should_exit = True


lan = Lan()
main_port = 8000
WINDOW_KEY = secrets.token_urlsafe(24)  # nuova a ogni avvio, la conosce solo la finestra
main_server: uvicorn.Server | None = None


@asynccontextmanager
async def lifespan(_app):
    SOUNDS.mkdir(parents=True, exist_ok=True)
    engine.scan_sounds()
    save_settings()
    done = threading.Event()

    def watch():
        if os.environ.pop("PALMIX_ON", "") or settings["auto_on"]:
            try:
                engine.start()
            except Exception as e:
                engine.error = t("Microfono virtuale: {e}", e=e)
        while True:
            try:
                engine.sync()
                lan.sync(main_port)
                updater.tick()
            except Exception as e:
                print("sync:", e, file=sys.stderr)
            if done.wait(1.0):
                return

    thread = threading.Thread(target=watch, daemon=True)
    thread.start()
    yield
    done.set()
    thread.join(5)
    lan.stop()
    engine.stop()  # Ctrl+C, SIGTERM o "Esci": il microfono virtuale sparisce sempre


app = FastAPI(lifespan=lifespan, docs_url=None, redoc_url=None, openapi_url=None)


def no_code_page() -> str:
    return f"""<!doctype html><html lang="{language()}"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><title>PalMix</title>
<style>body{{background:#0e0f11;color:#f4f4f5;font:17px/1.5 system-ui,sans-serif;margin:0 auto;padding:18vh 26px 0;max-width:420px}}
h1{{font-size:25px;line-height:1.25;margin:0 0 14px}}li{{margin:9px 0}}ol{{padding-left:22px}}</style>
<h1>{t("Collega il telefono con il codice QR")}</h1>
<p>{t("Scrivere l'indirizzo a mano non basta: il codice QR contiene la chiave d'accesso.")}</p>
<ol><li>{t("Sul PC, in PalMix, premi il pulsante del telefono in alto.")}</li><li>{t("Inquadra il codice QR con la fotocamera.")}</li></ol>
<p>{t("Basta farlo una volta per ogni browser.")}</p></html>"""


@app.middleware("http")
async def guard(request: Request, call_next):
    """Sul PC entra solo la finestra di PalMix, con la chiave di questa sessione; dalla LAN
    serve il codice del QR. I controlli su Host e Origin impediscono ad altri siti aperti
    nel browser di comandare il mixer."""
    host = request.headers.get("host", "")
    origin = request.headers.get("origin")
    if origin and urlsplit(origin).netloc != host:
        return JSONResponse({"detail": t("Origine non ammessa")}, 403)
    local = (request.client.host in ("127.0.0.1", "::1")
             and urlsplit(f"//{host}").hostname in ("localhost", "127.0.0.1", "::1"))
    request.state.local = local
    if local and request.url.path == "/api/ping":  # per riconoscere un PalMix già aperto
        return JSONResponse({"app": "palmix"})
    cookie, code, age = ("palmix_app", WINDOW_KEY, None) if local else ("palmix", settings["token"], 31536000)

    def valid(given):
        return hmac.compare_digest((given or "").encode(), code.encode())
    if request.url.path == "/" and valid(request.query_params.get("k")):
        r = RedirectResponse("/")
        # "lax" e non "strict": il QR si apre da un'altra app, e con "strict" il browser non
        # rimanderebbe il cookie subito dopo. Le richieste POST restano protette da Origin.
        r.set_cookie(cookie, code, max_age=age, httponly=True, samesite="lax")
        return r
    if not valid(request.cookies.get(cookie)):
        if local:
            return PlainTextResponse(t("PalMix si usa dalla sua finestra, non dal browser."), 403)
        if request.url.path == "/":
            return HTMLResponse(no_code_page(), 401)
        return JSONResponse({"detail": t("Inquadra il codice QR mostrato da PalMix sul PC")}, 401)
    response = await call_next(request)
    response.headers["Cache-Control"] = "no-cache"
    return response


def only_local(request: Request):
    if not request.state.local:
        raise HTTPException(403, t("Si può fare solo dal PC"))


@app.get("/api/state")
def state():
    return {
        "app": "palmix",
        "on": engine.running,
        "mic_name": engine.backend.mic_name,
        "settings": {k: v for k, v in settings.items() if k != "token"},
        "levels": engine.levels,
        "playing": engine.playing(),
        "loading": list(engine.loading),
        "xruns": engine.backend.xruns,
        "update": updater.state,
        "error": engine.error or engine.denoise_error or engine.notice or getattr(engine.backend, "app_error", ""),
    }


@app.get("/api/info")
def info(request: Request):
    """Dati che cambiano di rado."""
    if request.state.local:
        updates.works()  # la finestra è arrivata fin qui
    return {"version": __version__, "lang": language(), "voices": {k: t(v) for k, v in VOICES.items()},
            "effects": {k: t(v) for k, v in EFFECTS.items()}, "lists": {k: t(v[0]) for k, v in online.LISTS.items()},
            "setup": (s := engine.backend.setup()) and {**s, "text": t(s["text"])}, "local": request.state.local}


@app.get("/api/devices")
def devices():
    return engine.backend.devices()


@app.get("/api/sounds")
def sounds():
    return engine.scan_sounds()


@app.put("/api/sounds/{filename}")
async def upload(filename: str, request: Request):
    data = bytearray()
    async for chunk in request.stream():
        data += chunk
        if len(data) > MAX_UPLOAD:
            raise HTTPException(413, t("{name} supera i 40 MB", name=filename))
    try:
        return {"name": engine.add_sound(filename, bytes(data))}
    except ValueError as e:
        raise HTTPException(422, str(e))


@app.post("/api/sounds/folder")
def open_folder(request: Request):
    only_local(request)
    if WINDOWS:
        os.startfile(SOUNDS)
    else:
        subprocess.Popen(["xdg-open", str(SOUNDS)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                         start_new_session=True)
    return state()


@app.get("/api/online")
def online_page(q: str = Query("", max_length=100), which: str = "it", page: int = Query(1, ge=1, le=1000)):
    if which not in online.LISTS:
        raise HTTPException(422, t("Elenco sconosciuto"))
    try:
        return online.page(q.strip(), which, page)
    except online.OnlineError as e:
        raise HTTPException(502, str(e))


@app.post("/api/settings")
def change(patch: Settings):
    new = patch.model_dump(exclude_none=True)
    if "effects" in new:
        if set(new["effects"]) - set(VOICES) - set(EFFECTS):
            raise HTTPException(422, t("Effetto sconosciuto"))
        if len(set(new["effects"]) & set(VOICES)) > 1:
            raise HTTPException(422, t("Si può usare una sola voce alla volta"))
    settings.update(new)
    set_language(settings["lang"])
    save_settings()
    if new.keys() & {"mic", "app", "monitor", "denoise", "hear"}:
        engine.sync()
    return state()


@app.post("/api/favorite")
def favorite(f: Favorite):
    others = [x for x in settings["favorites"] if x["id"] != f.id]
    settings["favorites"] = others + ([f.model_dump(exclude={"on"})] if f.on else [])
    save_settings()
    return state()


@app.post("/api/update/check")
def update_check(request: Request):
    only_local(request)
    updater.check()
    return state()


@app.post("/api/update")
def update(request: Request):
    """Scarica la nuova versione e riavvia PalMix; se il microfono era acceso, si riaccende."""
    global restart
    only_local(request)
    if updater.install():
        restart = True
        if engine.running:
            os.environ["PALMIX_ON"] = "1"
        main_server.should_exit = True
    return state()


@app.post("/api/power")
def power(p: Switch):
    try:
        engine.start() if p.on else engine.stop()
    except Exception as e:
        raise HTTPException(500, str(e))
    return state()


@app.post("/api/play")
def play(p: Play):
    if p.name not in engine.files and not online.is_online(p.name):
        raise HTTPException(404, t("Suono non trovato: forse è stato tolto dalla cartella"))
    try:
        engine.play(p.name)
    except RuntimeError as e:
        raise HTTPException(409, str(e))
    return state()


@app.post("/api/stop")
def stop(s: Stop):
    engine.stop_sounds(s.name)
    return state()


def phone_info() -> dict:
    url = lan.url()
    svg = io.BytesIO()
    if url:
        segno.make(url, error="m").save(svg, kind="svg", scale=5, border=2, dark="#1c1917", light="#fff",
                                        xmldecl=False, svgns=True)
    return {"on": settings["lan"], "url": url, "qr": svg.getvalue().decode(), "error": lan.error}


@app.get("/api/phone")
def phone(request: Request):
    only_local(request)
    return phone_info()


@app.post("/api/phone")
def phone_switch(p: Switch, request: Request):
    only_local(request)
    settings["lan"] = p.on
    save_settings()
    lan.sync(main_port)
    return phone_info()


app.mount("/", StaticFiles(directory=STATIC, html=True))


# --- avvio ----------------------------------------------------------------------

def already_running(port: int) -> bool:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/ping", timeout=1) as r:
            return json.load(r).get("app") == "palmix"
    except (OSError, ValueError, AttributeError):
        return False


def main():
    global main_port, main_server
    if sys.stdout is None or sys.stderr is None:  # Windows senza console
        CONFIG.parent.mkdir(parents=True, exist_ok=True)
        sys.stdout = sys.stderr = open(CONFIG.parent / "palmix.log", "w", encoding="utf-8", buffering=1)
    ap = argparse.ArgumentParser(prog="palmix", description=t("Mixer, effetti voce e soundboard per il microfono"))
    ap.add_argument("--lan", action="store_true", help=t("attiva l'accesso dal telefono"))
    ap.add_argument("--port", type=int, help=t("porta (predefinita: 8000, o la prima libera)"))
    a = ap.parse_args()

    sock = None
    for port in [a.port] if a.port else range(8000, 8010):
        if already_running(port):
            print(t("PalMix è già aperto"))
            updates.not_counted()
            window.open_window(f"http://localhost:{port}")
            return
        try:
            sock = socket.create_server(("127.0.0.1", port))
            break
        except OSError:
            continue
    if not sock:
        sys.exit(t("Nessuna porta libera per PalMix"))
    main_port = port
    if a.lan:
        settings["lan"] = True

    print("\n  " + t("PalMix è aperto nella sua finestra"))
    if a.lan and lan_ip():
        print(f"  {t('Dal telefono')}  http://{lan_ip()}:{port}/?k={settings['token']}")
    print("  " + t("Ctrl+C per uscire (rimuove il microfono virtuale)") + "\n", flush=True)
    main_server = uvicorn.Server(uvicorn.Config(
        app, log_level="warning", access_log=False, timeout_graceful_shutdown=2))
    failed = False

    def show():
        nonlocal failed
        while not main_server.started:
            time.sleep(0.05)
        failed = not window.open_window(f"http://localhost:{port}/?k={WINDOW_KEY}")
        main_server.should_exit = True  # finestra chiusa: si chiude tutto
    threading.Thread(target=show, daemon=True).start()
    try:
        main_server.run(sockets=[sock])
    except KeyboardInterrupt:
        pass
    finally:
        window.close_window()
    # Uscita diretta: il thread audio di PipeWire è ancora vivo e non deve trovare Python a metà chiusura.
    for stream in (sys.stdout, sys.stderr):
        stream.flush()
    if restart:
        os.environ.pop("PALMIX_ACTIVE", None)  # si sceglie di nuovo il codice, trovando l'aggiornamento
        command = [sys.executable, "-s", "-m", "palmix", *sys.argv[1:]]
        if WINDOWS:
            subprocess.Popen(command)
        else:
            os.execv(command[0], command)  # stesso processo: dentro il flatpak è l'unico che conta
    os._exit(1 if failed else 0)


if __name__ == "__main__":
    main()
