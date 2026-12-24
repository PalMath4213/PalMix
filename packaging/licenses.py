"""Licenze delle librerie contenute nel programma.  licenses.py metadata.json uscita.txt"""
import json, sys
from collections import defaultdict
from pathlib import Path

data = json.load(open(sys.argv[1]))
nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
used, todo = set(), [data["resolve"]["root"]]
while todo:  # solo ciò che finisce nel programma: non gli strumenti per compilarlo
    node = todo.pop()
    if node not in used:
        used.add(node)
        todo += [d["pkg"] for d in nodes[node]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
texts = defaultdict(list)
for p in sorted(data["packages"], key=lambda p: p["name"]):
    if p["id"] not in used or p["name"] == "palmix":
        continue
    folder = Path(p["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.upper().startswith(("LICEN", "COPYING", "NOTICE"))]
    name = f"{p['name']} {p['version']} ({p['license'] or 'see file'})"
    for f in files:
        texts[f.read_text(errors="replace").strip()].append(name)
    if not files:
        texts["(no license file in the package: see " + (p["repository"] or p["name"]) + ")"].append(name)
with open(sys.argv[2], "w") as out:
    out.write("PalMix includes these libraries, each under its own license.\n")
    for text, names in texts.items():
        out.write("\n" + "=" * 80 + "\n" + "\n".join(dict.fromkeys(names)) + "\n" + "-" * 80 + "\n" + text + "\n")
