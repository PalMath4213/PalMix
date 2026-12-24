"""Tutto ciò che tocca PipeWire: microfono virtuale (pactl) e collegamenti (pw-link).

I collegamenti si fanno per ID di porta, letti da `pw-dump`: i nomi possono
essere duplicati (es. due schede di Firefox), gli ID no.
"""
import json
import os
import subprocess

CLIENT_NAME = os.environ.get("PALMIX_NAME", "PalMix")  # la copia di prova ne usa un altro
MIC_NAME = CLIENT_NAME + "Mic"
ENV = {**os.environ, "LC_ALL": "C.UTF-8"}


def run(*cmd: str) -> str:
    p = subprocess.run(cmd, capture_output=True, text=True, env=ENV, timeout=5)
    if p.returncode:
        raise RuntimeError(f"{' '.join(cmd[:2])}: {p.stderr.strip() or p.stdout.strip()}")
    return p.stdout


# --- microfono virtuale -------------------------------------------------

def create_mic() -> str:
    """Crea la sorgente virtuale e restituisce l'ID del modulo.

    priority.session bassa: WirePlumber non deve mai sceglierla da solo come
    microfono predefinito di sistema.
    """
    return run(
        "pactl", "load-module", "module-null-sink",
        "media.class=Audio/Source/Virtual",
        f"sink_name={MIC_NAME}",
        "channel_map=front-left,front-right",
        f"sink_properties=device.description={MIC_NAME} priority.session=1 priority.driver=1",
    ).strip()


def remove_mics() -> int:
    """Scarica SOLO i moduli creati da PalMix (anche quelli rimasti da un crash)."""
    removed = 0
    for line in run("pactl", "list", "short", "modules").splitlines():
        cols = line.split("\t")
        if len(cols) > 2 and cols[1] == "module-null-sink" and f"sink_name={MIC_NAME} " in cols[2] + " ":
            run("pactl", "unload-module", cols[0])
            removed += 1
    return removed


# --- grafo --------------------------------------------------------------

class Graph:
    """Fotografia del grafo PipeWire in questo momento."""

    def __init__(self):
        self.nodes: dict[int, dict] = {}
        self.ports: dict[int, list[dict]] = {}
        self.links: set[tuple[int, int]] = set()
        self.default_sink = self.default_source = None

        for obj in json.loads(run("pw-dump")):
            kind = obj.get("type", "").rsplit(":", 1)[-1]
            info = obj.get("info") or {}
            props = info.get("props") or {}
            if kind == "Node":
                self.nodes[obj["id"]] = props
            elif kind == "Port":
                self.ports.setdefault(int(props.get("node.id", -1)), []).append({
                    "id": obj["id"],
                    "out": info.get("direction") == "output",
                    "name": props.get("port.name", ""),
                    "channel": props.get("audio.channel", ""),
                })
            elif kind == "Link":
                self.links.add((info.get("output-port-id"), info.get("input-port-id")))
            elif kind == "Metadata" and (obj.get("props") or {}).get("metadata.name") == "default":
                for m in obj.get("metadata") or []:
                    name = m["value"].get("name") if isinstance(m.get("value"), dict) else None
                    if m.get("key") == "default.audio.sink":
                        self.default_sink = name
                    elif m.get("key") == "default.audio.source":
                        self.default_source = name

        if self.default_source == MIC_NAME:
            # PalMixMic scelto come predefinito di sistema: PalMix ascolterebbe sé stesso
            real = [p for p in self.nodes.values() if p.get("media.class") == "Audio/Source" and p.get("node.name")]
            best = max(real, key=lambda p: int(p.get("priority.session") or 0), default={})
            self.default_source = best.get("node.name")

    def node(self, name: str | None) -> int | None:
        return next((i for i, p in self.nodes.items() if name and p.get("node.name") == name), None)

    def port(self, node: int | None, name: str) -> int | None:
        return next((p["id"] for p in self.ports.get(node, []) if p["name"] == name), None)

    def stereo(self, node: int | None, out: bool) -> tuple[int, int] | None:
        """Porte (sinistra, destra) di un nodo; se è mono la stessa porta due volte."""
        ports = [p for p in self.ports.get(node, []) if p["out"] == out]
        if not ports:
            return None
        ports.sort(key=lambda p: p["id"])
        by_channel = {p["channel"]: p["id"] for p in ports}
        if "FL" in by_channel and "FR" in by_channel:
            return by_channel["FL"], by_channel["FR"]
        return ports[0]["id"], ports[min(1, len(ports) - 1)]["id"]

    def mics(self) -> list[dict]:
        return [
            {"id": p["node.name"], "label": p.get("node.description") or p["node.name"]}
            for p in self.nodes.values()
            if str(p.get("media.class", "")).startswith("Audio/Source")
            and p.get("node.name") not in (None, MIC_NAME)
        ]

    def app_streams(self) -> dict[str, list[int]]:
        """App che stanno riproducendo audio: chiave stabile -> nodi."""
        apps: dict[str, list[int]] = {}
        for node, p in self.nodes.items():
            if p.get("media.class") == "Stream/Output/Audio":
                apps.setdefault(app_key(p), []).append(node)
        return apps


def app_key(p: dict) -> str:
    name = p.get("application.name") or p.get("node.name") or "?"
    binary = p.get("application.process.binary") or ""
    return name if not binary or binary.lower() == name.lower() else f"{name} ({binary})"


def link(out_port: int, in_port: int) -> None:
    run("pw-link", str(out_port), str(in_port))


def unlink(out_port: int, in_port: int) -> None:
    run("pw-link", "-d", str(out_port), str(in_port))


if __name__ == "__main__":  # python -m palmix.pipewire -> pulizia d'emergenza
    print(f"Virtual microphones removed: {remove_mics()}")
