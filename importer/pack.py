"""Empaqueta las herramientas en un zip y escribe su suma SHA-256.

Uso: python pack.py <carpeta con los ejecutables> <nombre-del-zip>
"""
import hashlib
import sys
import zipfile
from pathlib import Path

src, out = Path(sys.argv[1]), Path(sys.argv[2])
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for f in sorted(src.iterdir()):
        if not f.is_file():
            continue
        info = zipfile.ZipInfo(f.name)
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = (0o755 if f.suffix in ("", ".exe") else 0o644) << 16
        z.writestr(info, f.read_bytes())
digest = hashlib.sha256(out.read_bytes()).hexdigest()
Path(str(out) + ".sha256").write_text(digest + "\n")
print(out, digest, out.stat().st_size // 1024 // 1024, "MB")
