"""Compila `spotsearch` con PyInstaller usando las mismas opciones que usa spotDL para su propio binario
(todas sus dependencias con --collect-all, más los datos de ytmusicapi y pykakasi), porque `import spotdl`
arrastra casi todo. Se ejecuta en el mismo entorno donde se instaló spotDL."""
import importlib.metadata as md
import os
import re
import sys

import PyInstaller.__main__ as pyinstaller

ROOT = os.path.dirname(os.path.abspath(__file__))
ENTRY = os.path.join(os.path.dirname(ROOT), "spotsearch_entry.py") if not os.path.exists("spotsearch_entry.py") else "spotsearch_entry.py"


def top_level(dist: str) -> list[str]:
    names = []
    for top, dists in md.packages_distributions().items():
        if dist.lower().replace("_", "-") in [d.lower().replace("_", "-") for d in dists]:
            names.append(top)
    return names


def main() -> int:
    modules = {"spotdl", "spotapi", "curl_cffi", "SpotipyFree"}
    for req in md.requires("spotdl") or []:
        if "extra ==" in req:
            continue
        dist = re.split(r"[\s;<>=!~\[(]", req.strip(), maxsplit=1)[0]
        modules.update(top_level(dist) or [dist.replace("-", "_")])
    args = [ENTRY, "--onefile", "--console", "--name", "spotsearch"]
    for m in sorted(modules):
        args += ["--collect-all", m]
    sep = os.pathsep
    try:
        import ytmusicapi
        args += ["--add-data", f"{os.path.join(os.path.dirname(ytmusicapi.__file__), 'locales')}{sep}ytmusicapi/locales"]
    except Exception as e:  # noqa: BLE001
        print("aviso: ytmusicapi sin locales:", e, file=sys.stderr)
    try:
        import pykakasi
        args += ["--add-data", f"{os.path.join(os.path.dirname(pykakasi.__file__), 'data')}{sep}pykakasi/data"]
    except Exception as e:  # noqa: BLE001
        print("aviso: pykakasi sin datos:", e, file=sys.stderr)
    try:
        import yt_dlp
        hooks = os.path.join(os.path.dirname(yt_dlp.__file__), "__pyinstaller")
        if os.path.isdir(hooks):
            args += ["--additional-hooks-dir", hooks]
    except Exception:  # noqa: BLE001
        pass
    pyinstaller.run(args)
    return 0


if __name__ == "__main__":
    sys.exit(main())
