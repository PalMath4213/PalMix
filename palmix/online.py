"""Catalogo Myinstants: elenco e ricerca al volo, audio scaricato solo in memoria."""
import html
import re
import ssl
import time
import urllib.error
from urllib.parse import quote, urlencode, urlsplit
from urllib.request import Request, urlopen

import certifi

from .i18n import t

TLS = ssl.create_default_context()
TLS.load_verify_locations(certifi.where())  # non tutti i sistemi hanno i certificati al solito posto

SITE = "https://www.myinstants.com"
MAX_BYTES = 10_000_000
PAGE_TTL = 600  # secondi: tornando su un elenco non si ricontatta il sito

LISTS = {
    "it": ("Popolari in Italia", "/it/index/it/"),
    "us": ("Popolari negli USA", "/it/index/us/"),
    "best": ("Migliori di sempre", "/it/best_of_all_time/it/"),
    "recent": ("Appena aggiunti", "/it/recent/"),
    "memes": ("Meme", "/it/categories/memes/"),
    "reactions": ("Reazioni", "/it/categories/reactions/"),
    "effects": ("Effetti sonori", "/it/categories/sound%20effects/"),
    "games": ("Giochi", "/it/categories/games/"),
    "anime": ("Anime e manga", "/it/categories/anime%20&%20manga/"),
    "movies": ("Film", "/it/categories/movies/"),
    "tv": ("Televisione", "/it/categories/television/"),
    "music": ("Musica", "/it/categories/music/"),
    "pranks": ("Scherzi", "/it/categories/pranks/"),
    "sports": ("Sport", "/it/categories/sports/"),
    "tiktok": ("TikTok", "/it/categories/tiktok%20trends/"),
    "viral": ("Virali", "/it/categories/viral/"),
    "whatsapp": ("Audio WhatsApp", "/it/categories/whatsapp%20audios/"),
}

_SOUND = re.compile(r"play\('(/media/sounds/[^'/]+)'")
_COLOR = re.compile(r"background-color:\s*(#[0-9a-fA-F]{6})\b")
_TITLE = re.compile(r'class="instant-link[^"]*"[^>]*>([^<]+)</a>')
_pages: dict[str, tuple[float, list[dict]]] = {}


class OnlineError(Exception):
    pass


def is_online(name: str) -> bool:
    """I suoni locali hanno percorsi relativi, quindi non iniziano mai con '/'."""
    return re.fullmatch(r"/media/sounds/[^/\\?#\s]+", name) is not None


def _get(path: str) -> bytes:
    req = Request(SITE + path, headers={"User-Agent": "PalMix/1.0"})
    try:
        with urlopen(req, timeout=10, context=TLS) as r:
            if urlsplit(r.url).hostname != urlsplit(SITE).hostname:
                raise OnlineError(t("Myinstants rimanda a un altro sito"))
            data = r.read(MAX_BYTES + 1)
    except urllib.error.HTTPError:
        raise
    except OSError as e:
        raise OnlineError(t("Myinstants non è raggiungibile")) from e
    if len(data) > MAX_BYTES:
        raise OnlineError(t("File troppo grande"))
    return data


def page(query: str, which: str, number: int) -> list[dict]:
    """Una pagina di suoni [{id, title, color}]; vuota quando sono finiti."""
    if query:
        path = "/it/search/?" + urlencode({"name": query, "page": number})
    else:
        path = f"{LISTS[which][1]}?page={number}"
    cached = _pages.get(path)
    if cached and time.monotonic() - cached[0] < PAGE_TTL:
        return cached[1]
    try:
        text = _get(path).decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        if e.code != 404:  # 404 = nessun risultato, o pagine finite
            raise OnlineError(t("Myinstants ha risposto con errore {code}", code=e.code)) from e
        text = ""
    items = []
    for block in text.split('<div class="instant">')[1:]:
        sound, title = _SOUND.search(block), _TITLE.search(block)
        if sound and title and is_online(html.unescape(sound[1])):
            color = _COLOR.search(block)
            items.append({"id": html.unescape(sound[1]), "title": html.unescape(title[1]).strip(),
                          "color": color[1] if color else ""})
    if len(_pages) > 200:
        _pages.clear()
    _pages[path] = (time.monotonic(), items)
    return items


def download(name: str) -> bytes:
    try:
        return _get(quote(name, safe="/%"))
    except urllib.error.HTTPError as e:
        raise OnlineError(t("Suono non disponibile (errore {code})", code=e.code)) from e
