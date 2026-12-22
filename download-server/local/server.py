#!/usr/bin/env python3
"""Puente local de descargas de Iker's Music Player.

Corre en tu PC SOLO mientras tú lo decides (botón START en el reproductor):
  1. escucha únicamente en 127.0.0.1,
  2. abre un Cloudflare Tunnel rápido,
  3. se registra en la API de Netlify (que comprueba que le llega),
  4. ejecuta spotDL / Yubal / ffmpeg para los trabajos que Netlify le reenvía.

No hay reconexión automática: si el túnel se cae o el reproductor se cierra, se apaga solo.
Solo usa la biblioteca estándar de Python (3.9+).
"""
from __future__ import annotations

import argparse
import hashlib
import hmac
import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import uuid
from collections import deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qsl, urlsplit

IS_WINDOWS = os.name == "nt"
EXE = ".exe" if IS_WINDOWS else ""
AUDIO = "mp3"
SIGNATURE_WINDOW = 60  # segundos de tolerancia entre el reloj de Netlify y el tuyo
TUNNEL_RE = re.compile(r"https://[a-z0-9][a-z0-9-]*\.trycloudflare\.com")

# ───────────────────────────── Utilidades ─────────────────────────────


def now() -> float:
    return time.time()


_log_lock = threading.Lock()


def log(msg: str) -> None:
    """Una línea con hora en stderr y, si LOG_FILE está definido, en ese archivo (se vacía al pasar de 1 MB).
    Nunca se escriben claves ni tokens: solo estados y errores."""
    line = f"{time.strftime('%H:%M:%S')} {msg}"
    print(line, file=sys.stderr, flush=True)
    path = os.environ.get("LOG_FILE", "")
    if not path:
        return
    with _log_lock:
        try:
            p = Path(path)
            if p.exists() and p.stat().st_size > 1 << 20:
                p.write_text("", encoding="utf-8")
            with p.open("a", encoding="utf-8") as f:
                f.write(line + "\n")
        except OSError:
            pass


def iso(ts: float | None) -> str | None:
    return None if ts is None else time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(ts))


def safe_name(name: str) -> str:
    cleaned = "".join("_" if (ord(c) < 32 or c in '<>:"/\\|?*{}') else c for c in name)
    cleaned = cleaned.strip().strip(".").strip()[:80].strip()
    return cleaned or "Importada"


def _valid_id(value: str, lo: int, hi: int) -> bool:
    return lo <= len(value) <= hi and re.fullmatch(r"[A-Za-z0-9_-]+", value) is not None


def detect(raw: str) -> tuple[str, str]:
    """Devuelve (motor, url limpia) o lanza ValueError. Mismas reglas que la app y que Netlify."""
    text = (raw or "").strip()
    bad = ValueError("Dirección no válida: usa una playlist, álbum o canción de Spotify o YouTube Music")
    if not text or any(c.isspace() or ord(c) < 32 for c in text) or len(text) > 400:
        raise bad
    if text.startswith("spotify:"):
        parts = text.split(":")
        if len(parts) == 3 and parts[1] in ("playlist", "album", "track") and _valid_id(parts[2], 22, 22):
            return "spotify", f"https://open.spotify.com/{parts[1]}/{parts[2]}"
        raise bad
    m = re.fullmatch(r"https?://([^/?#]+)/?([^?#]*)(?:\?([^#]*))?(?:#.*)?", text)
    if not m:
        raise bad
    host, path, query = m.group(1).lower(), m.group(2).strip("/"), m.group(3) or ""
    params = dict(kv.split("=", 1) for kv in query.split("&") if "=" in kv)
    if host == "open.spotify.com":
        parts = path.split("/")
        if parts and parts[0].startswith("intl-"):
            parts = parts[1:]
        if len(parts) == 2 and parts[0] in ("playlist", "album", "track") and _valid_id(parts[1], 22, 22):
            return "spotify", f"https://open.spotify.com/{parts[0]}/{parts[1]}"
        raise bad
    if host == "youtu.be":
        vid = path.split("/")[0]
        if not _valid_id(vid, 11, 11):
            raise bad
        lst = params.get("list", "")
        if _valid_id(lst, 10, 64) and not lst.startswith("RD"):
            return "youtube-music", f"https://music.youtube.com/playlist?list={lst}"
        return "youtube-music", f"https://music.youtube.com/watch?v={vid}"
    if host in ("music.youtube.com", "www.youtube.com", "youtube.com", "m.youtube.com"):
        lst = params.get("list", "")
        vid = params.get("v", "")
        if path in ("playlist", "watch") and _valid_id(lst, 10, 64) and not lst.startswith("RD"):
            return "youtube-music", f"https://music.youtube.com/playlist?list={lst}"
        if path == "watch" and _valid_id(vid, 11, 11):
            return "youtube-music", f"https://music.youtube.com/watch?v={vid}"
    raise bad


def sign(secret: str, method: str, path: str, body: bytes, ts: int | None = None, nonce: str | None = None) -> dict[str, str]:
    """Firma HMAC-SHA256 de la petición. El nonce (distinto en cada petición) impide repetirla."""
    ts = int(now()) if ts is None else ts
    nonce = nonce or uuid.uuid4().hex
    digest = hashlib.sha256(body).hexdigest()
    mac = hmac.new(secret.encode(), f"{ts}.{nonce}.{method.upper()}.{path}.{digest}".encode(), hashlib.sha256).hexdigest()
    return {"X-Bridge-Timestamp": str(ts), "X-Bridge-Nonce": nonce, "X-Bridge-Signature": mac}


class ReplayCache:
    """Recuerda las firmas vistas durante la ventana de validez para que no se puedan repetir."""

    def __init__(self) -> None:
        self._seen: dict[str, float] = {}
        self._lock = threading.Lock()

    def check_and_add(self, signature: str) -> bool:
        t = now()
        with self._lock:
            for k in [k for k, v in self._seen.items() if v < t]:
                del self._seen[k]
            if signature in self._seen:
                return False
            self._seen[signature] = t + SIGNATURE_WINDOW * 2
            return True


def verify(secret: str, method: str, path: str, body: bytes, headers, replay: ReplayCache) -> bool:
    ts_raw, got = headers.get("X-Bridge-Timestamp", ""), headers.get("X-Bridge-Signature", "")
    nonce = headers.get("X-Bridge-Nonce", "")
    if not secret or not ts_raw.isdigit() or len(got) != 64 or not re.fullmatch(r"[A-Za-z0-9-]{16,64}", nonce):
        return False
    ts = int(ts_raw)
    if abs(now() - ts) > SIGNATURE_WINDOW:
        return False
    want = sign(secret, method, path, body, ts, nonce)["X-Bridge-Signature"]
    return hmac.compare_digest(want, got) and replay.check_and_add(nonce)


def strip_ansi(s: str) -> str:
    return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", s).strip()


def kill_tree(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    try:
        if IS_WINDOWS:
            subprocess.run(["taskkill", "/PID", str(proc.pid), "/T", "/F"], capture_output=True, timeout=15,
                           creationflags=0x08000000)
        else:
            os.killpg(proc.pid, signal.SIGKILL)
    except (OSError, subprocess.SubprocessError):
        pass
    try:
        proc.kill()
    except OSError:
        pass
    try:
        proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        pass


def popen(cmd: list[str], cwd: Path, env: dict[str, str]) -> subprocess.Popen:
    kwargs: dict = {}
    if IS_WINDOWS:
        kwargs["creationflags"] = 0x08000000 | 0x00000200  # sin ventana + grupo propio
    else:
        kwargs["start_new_session"] = True
    return subprocess.Popen(cmd, cwd=str(cwd), env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, **kwargs)


# ───────────────────────────── Configuración ─────────────────────────────


class Config:
    def __init__(self, env=os.environ) -> None:
        self.bridge_secret = env.get("BRIDGE_SECRET", "")
        self.register_key = env.get("REGISTER_KEY", "")
        self.local_token = env.get("LOCAL_TOKEN", "")
        self.netlify_url = env.get("NETLIFY_URL", "").rstrip("/")
        self.download_dir = Path(env.get("DOWNLOAD_DIR", str(Path.home() / "Music" / "Importadas")))
        self.tools_dir = Path(env.get("TOOLS_DIR", "."))
        self.cookies = env.get("COOKIES_FILE", "")
        self.max_jobs = max(1, min(4, int(env.get("MAX_JOBS", "2"))))
        self.max_queue = max(1, min(100, int(env.get("MAX_QUEUE", "20"))))
        self.idle_timeout = int(env.get("IDLE_TIMEOUT", "600"))
        self.min_free_mb = max(0, int(env.get("MIN_FREE_MB", "500")))
        # En Windows el paquete trae todo; en Linux/Android (Termux) Yubal no suele estar y es opcional.
        default_opt = "" if IS_WINDOWS else "yubal"
        self.optional_tools = {t.strip() for t in env.get("OPTIONAL_TOOLS", default_opt).split(",") if t.strip()}
        # Argumentos extra para spotDL (p. ej. "--yt-dlp-args '--js-runtimes node'" en Termux)
        try:
            self.spotdl_extra = shlex.split(env.get("SPOTDL_EXTRA", ""))
        except ValueError:
            self.spotdl_extra = []
        self.no_tunnel = env.get("NO_TUNNEL") == "1"
        self.no_register = env.get("NO_REGISTER") == "1"

    def tool(self, name: str) -> Path:
        """Herramienta del paquete; si no está ahí (Termux/Linux), la del sistema (PATH)."""
        own = self.tools_dir / f"{name}{EXE}"
        if own.exists():
            return own
        found = shutil.which(name)
        return Path(found) if found else own

    def optional(self, name: str) -> bool:
        return name in self.optional_tools

    def problems(self) -> list[str]:
        out = []
        if len(self.bridge_secret) < 24:
            out.append("BRIDGE_SECRET falta o es demasiado corto")
        if len(self.local_token) < 16:
            out.append("LOCAL_TOKEN falta o es demasiado corto")
        if not self.no_register and (not self.netlify_url.startswith("https://") or len(self.register_key) < 24):
            out.append("NETLIFY_URL (https) y REGISTER_KEY son obligatorios")
        return out


# ───────────────────────────── Trabajos ─────────────────────────────

QUEUED, PROCESSING, COMPLETED, FAILED, CANCELLED = "QUEUED", "PROCESSING", "COMPLETED", "FAILED", "CANCELLED"


class Cancelled(Exception):
    pass


class Job:
    def __init__(self, engine: str, url: str) -> None:
        self.id = uuid.uuid4().hex[:16]
        self.engine, self.url = engine, url
        self.status = QUEUED
        self.name = ""
        self.total = 0
        self.processed = 0
        self.path = ""
        self.files: list[Path] = []
        self.created = now()
        self.started: float | None = None
        self.finished: float | None = None
        self.error = ""
        self.cancel = threading.Event()
        self.proc: subprocess.Popen | None = None
        self.tail: deque[str] = deque(maxlen=40)

    def public(self) -> dict:
        pending = max(0, self.total - self.processed)
        progress = 100 if self.status == COMPLETED else (round(100 * self.processed / self.total) if self.total else 0)
        files = []
        for i, f in enumerate(self.files):
            try:
                size = f.stat().st_size
            except OSError:
                size = 0
            try:
                rel = f.relative_to(self.path).as_posix() if self.path else f.name
            except ValueError:
                rel = f.name
            files.append({"index": i, "name": f.name, "rel": rel, "size": size})
        return {
            "id": self.id, "engine": self.engine, "url": self.url, "status": self.status, "progress": progress,
            "name": self.name, "processed": self.processed, "pending": pending, "total": self.total,
            "path": self.path, "started_at": iso(self.started), "finished_at": iso(self.finished),
            "created_at": iso(self.created), "error": self.error or None, "files": files,
        }


def audio_files(folder: Path) -> list[tuple[Path, float]]:
    found = []
    for p in folder.rglob("*"):
        if p.suffix.lower() == f".{AUDIO}" and p.is_file():
            try:
                found.append((p, p.stat().st_mtime))
            except OSError:
                pass
    return found


def leading_number(p: Path) -> int:
    m = re.match(r"\d+", p.name)
    return int(m.group()) if m else 10**12


def parse_m3u(text: str, base: Path, root: Path | None = None) -> list[Path]:
    root = (root or base).resolve()
    out = []
    for line in text.lstrip("\ufeff").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        p = Path(os.path.normpath(base / line.replace("\\", "/")))
        # Solo canciones de verdad y dentro de la carpeta de descargas: una línea rara no saca nada de fuera.
        if p.suffix.lower() == f".{AUDIO}" and root in p.resolve().parents and p.is_file():
            out.append(p)
    return out


class Engines:
    """Ejecuta spotDL y Yubal para un trabajo. Sin shell: siempre listas de argumentos."""

    def __init__(self, cfg: Config) -> None:
        self.cfg = cfg

    def env(self) -> dict[str, str]:
        e = dict(os.environ)
        e["PATH"] = str(self.cfg.tools_dir) + os.pathsep + e.get("PATH", "")
        e.update({"NO_COLOR": "1", "TERM": "dumb", "PYTHONUTF8": "1", "PYTHONIOENCODING": "utf-8", "COLUMNS": "200"})
        if "LD_LIBRARY_PATH_ORIG" in e:
            e["LD_LIBRARY_PATH"] = e["LD_LIBRARY_PATH_ORIG"]
        else:
            e.pop("LD_LIBRARY_PATH", None)
        for k in ("LD_PRELOAD", "PYTHONHOME", "PYTHONPATH", "BRIDGE_SECRET", "REGISTER_KEY", "LOCAL_TOKEN"):
            e.pop(k, None)  # las herramientas no necesitan (ni deben ver) los secretos
        return e

    def search(self, query: str, limit: int = 15) -> list[dict]:
        """Busca canciones en Spotify con `spotsearch` (una herramienta del paquete). Devuelve una lista corta."""
        exe = self.cfg.tool("spotsearch")
        if not exe.exists():
            raise FileNotFoundError("Falta la herramienta de búsqueda en el paquete. Actualiza las herramientas.")
        try:
            r = subprocess.run([str(exe), query], capture_output=True, timeout=45, env=self.env(), stdin=subprocess.DEVNULL,
                               creationflags=0x08000000 if IS_WINDOWS else 0)
        except subprocess.TimeoutExpired as e:
            raise TimeoutError("Spotify tardó demasiado en responder") from e
        text = r.stdout.decode("utf-8", "replace")
        start = text.find("[")
        try:
            items = json.loads(text[start:]) if start >= 0 else []
        except ValueError:
            items = []
        if r.returncode != 0 and not items:
            raise RuntimeError("La búsqueda en Spotify falló")
        out = []
        for it in items[:limit]:
            tid = str(it.get("id", ""))
            if not re.fullmatch(r"[A-Za-z0-9]{22}", tid):
                continue
            out.append({"id": tid, "title": str(it.get("title", ""))[:120], "artist": str(it.get("artist", ""))[:100],
                        "album": str(it.get("album", ""))[:100], "duration_ms": int(it.get("duration_ms") or 0),
                        "url": f"https://open.spotify.com/track/{tid}"})
        return out

    def run(self, job: Job, cmd: list[str], cwd: Path, idle: int, tick) -> tuple[int, str, list[str]]:
        """Lanza y espera. `tick()` devuelve un contador de avance; sin avance durante `idle` s se corta."""
        if job.cancel.is_set():
            raise Cancelled()
        proc = popen(cmd, cwd, self.env())
        job.proc = proc
        out_parts: list[str] = []
        tail: deque[str] = deque(maxlen=40)

        def reader(stream, keep: bool) -> None:
            buf = b""
            while True:
                chunk = stream.read1(4096) if hasattr(stream, "read1") else stream.read(4096)
                if not chunk:
                    break
                buf += chunk
                parts = re.split(rb"[\r\n]", buf)
                buf = parts.pop()
                for line in parts:
                    text = line.decode("utf-8", "replace")
                    if keep and sum(map(len, out_parts)) < 8 << 20:
                        out_parts.append(text + "\n")
                    clean = strip_ansi(text)
                    if clean:
                        tail.append(clean)
                        job.tail.append(clean)

        threads = [threading.Thread(target=reader, args=(proc.stdout, True), daemon=True),
                   threading.Thread(target=reader, args=(proc.stderr, False), daemon=True)]
        for t in threads:
            t.start()
        last, changed = -1, now()
        try:
            while True:
                time.sleep(0.4)
                if job.cancel.is_set():
                    kill_tree(proc)
                    raise Cancelled()
                n = tick()
                if n != last:
                    last, changed = n, now()
                elif now() - changed > idle:
                    kill_tree(proc)
                    raise RuntimeError("La herramienta se quedó sin avanzar y se detuvo")
                code = proc.poll()
                if code is not None:
                    break
        finally:
            job.proc = None
            if proc.poll() is None:
                kill_tree(proc)
        for t in threads:
            t.join(timeout=3)
        for stream in (proc.stdout, proc.stderr):
            try:
                stream.close()
            except OSError:
                pass
        return code, "".join(out_parts), list(tail)

    @staticmethod
    def explain(tail: list[str], what: str) -> str:
        blob = " ".join(tail).lower()
        if any(k in blob for k in ("authentication required", "sign in to confirm", "not a bot", "provide a cookies")):
            return ("YouTube pide iniciar sesión para bajar este audio. Exporta tus cookies a un cookies.txt "
                    "y pon su ruta en la app (mejor con una cuenta secundaria).")
        if any(k in blob for k in ("rate limit", "rate/request limit", "too many requests")) or re.search(r"\b429\b", blob):
            return "Spotify está limitando las peticiones del servidor. Prueba otra vez en unos minutos."
        if any(k in blob for k in ("private playlist", "not a public", "playlist is private", "404 client error", "resource not found", "invalid id")):
            return "No se pudo leer la lista: ¿es privada o la dirección está mal? Debe ser pública."
        if any(k in blob for k in ("ffmpeg was not found", "ffmpeg is not installed", "ffmpeg not found")):
            return "Falta FFmpeg en el servidor. Actualiza las herramientas."
        return f"{what} ({' · '.join(tail[-3:])})" if tail else what

    # ── Spotify ──
    def spotify(self, job: Job) -> None:
        cfg = self.cfg
        cfg.download_dir.mkdir(parents=True, exist_ok=True)
        tmp = cfg.download_dir / f".lista-{job.id}.spotdl"
        ffmpeg = str(cfg.tool("ffmpeg"))
        cookies = ["--cookie-file", cfg.cookies] if cfg.cookies else []
        try:
            job.name = "Leyendo la lista…"
            code, _, tail = self.run(job, [str(cfg.tool("spotdl")), "save", job.url, "--save-file", str(tmp),
                                           "--ffmpeg", ffmpeg, *cookies, *cfg.spotdl_extra], cfg.download_dir, 240, lambda: 0)
            try:
                songs = json.loads(tmp.read_text("utf-8"))
            except (OSError, ValueError):
                songs = []
            if not isinstance(songs, list) or not songs:
                raise RuntimeError(self.explain(tail, "No se encontró ninguna canción. ¿La playlist es pública?"))
            job.total = len(songs)
            first = songs[0] if isinstance(songs[0], dict) else {}
            name = (first.get("list_name") or first.get("name") or "Spotify").strip() or "Spotify"
            job.name = name
            folder = cfg.download_dir / safe_name(name)
            folder.mkdir(parents=True, exist_ok=True)
            job.path = str(folder)
            cmd = [str(cfg.tool("spotdl")), "download", str(tmp), "--ffmpeg", ffmpeg, "--format", AUDIO,
                   "--bitrate", "192k", "--threads", "4", "--simple-tui", "--overwrite", "skip",
                   "--output", "{list-position} - {artists} - {title}.{output-ext}", *cookies, "--lyrics", *cfg.spotdl_extra]

            def tick() -> int:
                job.processed = min(job.total, len(audio_files(folder)))
                return job.processed

            code, _, tail = self.run(job, cmd, folder, cfg.idle_timeout, tick)
            files = sorted((p for p, _ in audio_files(folder)), key=lambda p: (leading_number(p), str(p)))
            job.processed = min(job.total, len(files))
            if not files:
                raise RuntimeError(self.explain(tail, "No se pudo descargar ninguna canción"))
            job.files = files
        finally:
            try:
                tmp.unlink()
            except OSError:
                pass

    # ── YouTube Music ──
    def youtube(self, job: Job) -> None:
        cfg = self.cfg
        base = cfg.download_dir / "YouTube Music"
        base.mkdir(parents=True, exist_ok=True)
        cookies = ["--cookies", cfg.cookies] if cfg.cookies else []
        job.name = "Leyendo la lista…"
        code, out, tail = self.run(job, [str(cfg.tool("yubal")), "meta", job.url, "--json", *cookies], base, 240,
                                   lambda: 0)
        lines = out.splitlines()
        start = next((i for i, l in enumerate(lines) if l.lstrip().startswith("[")), None)
        try:
            tracks = json.loads("\n".join(lines[start:])) if start is not None else []
        except ValueError:
            tracks = []
        if code != 0 or not tracks:
            raise RuntimeError(self.explain(tail, "No se encontró ninguna canción. ¿La lista es pública o «no listada»?"))
        job.total = len(tracks)
        first = tracks[0] if isinstance(tracks[0], dict) else {}
        job.name = (first.get("album") if job.total > 1 and first.get("album") else first.get("title")) or "YouTube Music"
        job.path = str(base)
        started = now() - 2

        def tick() -> int:
            job.processed = min(job.total, sum(1 for _, m in audio_files(base) if m >= started))
            return job.processed

        code, _, tail = self.run(job, [str(cfg.tool("yubal")), "download", job.url, str(base), "--codec", AUDIO,
                                       "--no-replaygain", *cookies], base, cfg.idle_timeout, tick)
        if code != 0:
            raise RuntimeError(self.explain(tail, "Yubal terminó con un error"))
        fresh = [p for p, m in audio_files(base) if m >= started]
        job.processed = min(job.total, len(fresh))
        files: list[Path] = []
        lists = [p for p in (base / "_Playlists").glob("*.m3u*") if p.stat().st_mtime >= started]
        if lists:
            newest = max(lists, key=lambda p: p.stat().st_mtime)
            files = parse_m3u(newest.read_text("utf-8", "replace"), newest.parent, base)
            job.name = newest.stem
        if not files:
            files = sorted(fresh, key=lambda p: (str(p.parent), leading_number(p), str(p)))
        if not files:
            raise RuntimeError(self.explain(tail, "No se pudo descargar ninguna canción"))
        job.files = files


class JobManager:
    def __init__(self, cfg: Config) -> None:
        self.cfg = cfg
        self.engines = Engines(cfg)
        self.jobs: dict[str, Job] = {}
        self.queue: deque[Job] = deque()
        self.cond = threading.Condition()
        self.accepting = True
        self.stopped = False
        self.workers = [threading.Thread(target=self._worker, daemon=True, name=f"worker-{i}")
                        for i in range(cfg.max_jobs)]
        for w in self.workers:
            w.start()

    def submit(self, engine: str, url: str) -> Job:
        with self.cond:
            if not self.accepting:
                raise PermissionError("El servidor se está apagando")
            # La misma lista pedida por dos personas a la vez: se comparte el trabajo (dos descargas
            # simultáneas escribirían los mismos archivos).
            for j in self.jobs.values():
                if j.url == url and j.engine == engine and j.status in (QUEUED, PROCESSING):
                    return j
            if engine != "spotify" and self.cfg.optional("yubal") and not self.cfg.tool("yubal").exists():
                raise ValueError("Este servidor no puede bajar de YouTube Music (le falta Yubal); usa una lista de Spotify")
            if len(self.queue) >= self.cfg.max_queue:
                raise OverflowError("Hay demasiados trabajos en cola")
            self._check_space()
            job = Job(engine, url)
            self.jobs[job.id] = job
            self.queue.append(job)
            self._trim()
            self.cond.notify()
            return job

    def _check_space(self) -> None:
        try:
            self.cfg.download_dir.mkdir(parents=True, exist_ok=True)
            free = shutil.disk_usage(self.cfg.download_dir).free
        except OSError:
            return
        if free < self.cfg.min_free_mb << 20:
            raise BufferError(f"Al servidor le queda poco espacio en el disco ({free >> 20} MB libres)")

    def _trim(self) -> None:
        done = [j for j in self.jobs.values() if j.status in (COMPLETED, FAILED, CANCELLED)]
        for j in sorted(done, key=lambda j: j.created)[:-50]:
            del self.jobs[j.id]

    def counts(self) -> tuple[int, int]:
        with self.cond:
            active = sum(1 for j in self.jobs.values() if j.status == PROCESSING)
            return active, len(self.queue)

    def get(self, job_id: str) -> Job | None:
        return self.jobs.get(job_id)

    def cancel(self, job: Job) -> None:
        job.cancel.set()
        with self.cond:
            if job in self.queue:
                self.queue.remove(job)
                job.status, job.finished = CANCELLED, now()

    def _worker(self) -> None:
        while True:
            with self.cond:
                while not self.queue and not self.stopped:
                    self.cond.wait()
                if self.stopped:
                    return
                job = self.queue.popleft()
                if job.cancel.is_set():
                    job.status, job.finished = CANCELLED, now()
                    continue
                job.status, job.started = PROCESSING, now()
            log(f"trabajo {job.id} ({job.engine}) empieza")
            try:
                (self.engines.spotify if job.engine == "spotify" else self.engines.youtube)(job)
                job.status = COMPLETED
            except Cancelled:
                job.status = CANCELLED
            except Exception as e:  # noqa: BLE001 - se informa al usuario, no se tumba el servidor
                job.status, job.error = FAILED, str(e)[:500]
            job.finished = now()
            log(f"trabajo {job.id} termina: {job.status}" + (f" ({job.error})" if job.error else ""))

    def stop(self) -> None:
        """Deja de aceptar, cancela todo y mata los procesos."""
        with self.cond:
            self.accepting = False
            pending = list(self.queue)
            self.queue.clear()
            for j in pending:
                j.cancel.set()
                j.status, j.finished = CANCELLED, now()
            running = [j for j in self.jobs.values() if j.status == PROCESSING]
        for j in running:
            j.cancel.set()
        deadline = now() + 15
        while now() < deadline and any(j.status == PROCESSING for j in running):
            time.sleep(0.1)
        for j in running:
            if j.proc:
                kill_tree(j.proc)
        with self.cond:
            self.stopped = True
            self.cond.notify_all()


# ───────────────────────────── Túnel y Netlify ─────────────────────────────


class Tunnel:
    def __init__(self, cfg: Config, port: int) -> None:
        self.cfg, self.port = cfg, port
        self.proc: subprocess.Popen | None = None
        self.url = ""
        self.state = "stopped"
        self.error = ""
        self.alive_check: threading.Event = threading.Event()

    def start(self, timeout: float = 45) -> str:
        exe = self.cfg.tool("cloudflared")
        if not exe.exists():
            raise RuntimeError("Falta cloudflared en el paquete de herramientas")
        self.state = "starting"
        cmd = [str(exe), "tunnel", "--no-autoupdate", "--protocol", "http2", "--url", f"http://127.0.0.1:{self.port}"]
        self.proc = popen(cmd, self.cfg.tools_dir, {**os.environ, "NO_COLOR": "1"})
        found = threading.Event()

        def pump(stream) -> None:
            for raw in iter(stream.readline, b""):
                m = TUNNEL_RE.search(raw.decode("utf-8", "replace"))
                if m and not self.url:
                    self.url = m.group(0)
                    found.set()

        for s in (self.proc.stdout, self.proc.stderr):
            threading.Thread(target=pump, args=(s,), daemon=True).start()
        end = now() + timeout
        while now() < end and not found.is_set():
            if self.proc.poll() is not None:
                self.state, self.error = "error", "cloudflared se cerró al arrancar"
                raise RuntimeError(self.error)
            time.sleep(0.2)
        if not found.is_set():
            self.stop()
            self.state, self.error = "error", "cloudflared no dio una dirección a tiempo"
            raise RuntimeError(self.error)
        self.state = "running"
        return self.url

    def running(self) -> bool:
        return self.proc is not None and self.proc.poll() is None

    def stop(self) -> None:
        if self.proc is not None:
            kill_tree(self.proc)
            self.proc = None
        if self.state != "error":
            self.state = "stopped"


def http_json(url: str, method: str = "GET", body: dict | None = None, headers: dict | None = None,
              timeout: float = 15) -> tuple[int, dict]:
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method, headers={"User-Agent": "ikers-bridge", **(headers or {})})
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            payload = r.read(1 << 20)
            code = r.status
    except urllib.error.HTTPError as e:
        payload, code = e.read(1 << 20), e.code
    try:
        return code, json.loads(payload or b"{}")
    except ValueError:
        return code, {}


# ───────────────────────────── Servidor ─────────────────────────────


class Bridge:
    def __init__(self, cfg: Config, parent_pid: int = 0) -> None:
        self.cfg = cfg
        self.parent_pid = parent_pid
        self.phase = "starting"  # starting | online | stopping | offline | error
        self.step = "Iniciando el puente"
        self.error = ""
        self.started_at = now()
        self.online_at: float | None = None
        self.jobs = JobManager(cfg)
        self.replay = ReplayCache()
        self.search_gate = threading.Semaphore(1)  # una búsqueda a la vez: poca RAM
        self.tools: dict[str, str] = {"spotdl": "unknown", "yubal": "unknown", "ffmpeg": "unknown"}
        self.registered = False
        self.tunnel: Tunnel | None = None
        self.httpd: ThreadingHTTPServer | None = None
        self.port = 0
        self.done = threading.Event()
        self.exit_event = threading.Event()
        self._stop_lock = threading.Lock()
        self._stopping = False

    # ── arranque ──
    def start(self, port: int = 0) -> None:
        self.httpd = ThreadingHTTPServer(("127.0.0.1", port), make_handler(self))
        self.httpd.daemon_threads = True
        self.port = self.httpd.server_address[1]
        threading.Thread(target=self.httpd.serve_forever, kwargs={"poll_interval": 0.5}, daemon=True).start()
        threading.Thread(target=self._boot, daemon=True).start()
        if self.parent_pid:
            threading.Thread(target=self._watch_parent, daemon=True).start()

    def _boot(self) -> None:
        try:
            self.step = "Comprobando spotDL, Yubal y FFmpeg (la primera vez Windows los escanea y tarda)"
            self._check_tools()
            if not self.cfg.no_tunnel:
                self.step = "Abriendo el túnel de Cloudflare"
                self.tunnel = Tunnel(self.cfg, self.port)
                url = self.tunnel.start()
                self.step = "Comprobando que el túnel llega a tu PC"
                self._self_check(url)
                threading.Thread(target=self._watch_tunnel, daemon=True).start()
            if not self.cfg.no_register:
                self.step = "Registrando el servidor en Netlify"
                self._register(self.tunnel.url if self.tunnel else "")
            if self._stopping:
                return
            self.step = ""
            self.phase, self.online_at = "online", now()
            log("ENCENDIDO" + (f" {self.tunnel.url}" if self.tunnel and self.tunnel.url else ""))
        except Exception as e:  # noqa: BLE001
            self.error = (f"{self.step}: " if self.step else "") + str(e)[:300]
            self.phase = "error"
            log("ERROR " + self.error)
            self.shutdown("error al arrancar", final_phase="error")

    def _check_tools(self) -> None:
        versions = {"spotdl": "--version", "yubal": "version", "ffmpeg": "-version"}

        def probe(name: str, arg: str) -> None:
            exe = self.cfg.tool(name)
            if not exe.exists():
                self.tools[name] = "missing"
                return
            try:
                r = subprocess.run([str(exe), arg], capture_output=True, timeout=40, env=self.jobs.engines.env(),
                                   stdin=subprocess.DEVNULL, creationflags=0x08000000 if IS_WINDOWS else 0)
                self.tools[name] = "ok" if r.returncode == 0 else "error"
            except (OSError, subprocess.SubprocessError):
                self.tools[name] = "error"

        versions["spotsearch"] = "--selftest"  # opcional; así Windows lo escanea ahora y la 1.ª búsqueda no tarda
        ts = [threading.Thread(target=probe, args=(n, a)) for n, a in versions.items()]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        bad = [n for n, s in self.tools.items()
               if s != "ok" and n != "spotsearch" and not (s == "missing" and self.cfg.optional(n))]
        if bad:
            raise RuntimeError("Herramientas no disponibles: " + ", ".join(f"{n} ({self.tools[n]})" for n in bad))

    def _self_check(self, url: str) -> None:
        """Comprueba que el túnel de verdad llega hasta este servidor."""
        path = "/bridge/health"
        last = ""
        for _ in range(8):  # el DNS del túnel tarda unos segundos en propagarse
            try:
                code, body = http_json(url + path, headers=sign(self.cfg.bridge_secret, "GET", path, b""), timeout=8)
                if code == 200 and body.get("ok"):
                    return
                last = f"HTTP {code}"
            except (OSError, urllib.error.URLError) as e:
                last = str(e)
            time.sleep(2.5)
        if "11001" in last or "getaddrinfo" in last or "Name or service" in last or "Temporary failure" in last:
            # Solo falla el DNS de ESTE PC (el de tu operadora tarda en conocer el túnel nuevo).
            # El túnel está abierto: la prueba que vale es la de Netlify desde fuera, que hace la app después.
            self.step = "Tu DNS no resuelve el túnel todavía; Netlify lo comprobará desde fuera"
            return
        raise RuntimeError(f"El túnel no responde ({last})")

    def _register(self, tunnel_url: str) -> None:
        code, body = 0, {}
        for attempt in range(8):  # el túnel nuevo tarda unos segundos en ser alcanzable desde fuera
            code, body = http_json(self.cfg.netlify_url + "/api/server/register", "POST",
                                   {"status": "online", "url": tunnel_url, "tools": self.tools},
                                   {"X-Register-Key": self.cfg.register_key}, timeout=30)
            if code != 502 or self._stopping:
                break
            self.step = f"Netlify aún no llega al túnel; reintento {attempt + 1} de 8"
            time.sleep(4)
        if code != 200 or body.get("status") != "online":
            raise RuntimeError(f"Netlify no aceptó el registro (HTTP {code}: {body.get('error', 'sin detalle')})")
        self.registered = True

    def _unregister(self) -> None:
        if not (self.registered and self.cfg.netlify_url):
            return
        try:
            http_json(self.cfg.netlify_url + "/api/server/register", "POST", {"status": "offline"},
                      {"X-Register-Key": self.cfg.register_key}, timeout=10)
        except (OSError, urllib.error.URLError):
            pass
        self.registered = False

    # ── vigilancia (sin reconexión: si algo falla, se apaga) ──
    def _watch_parent(self) -> None:
        while not self.done.wait(4):
            if not pid_alive(self.parent_pid):
                self.shutdown("el reproductor se cerró")
                return

    def _watch_tunnel(self) -> None:
        while not self.done.wait(5):
            if self.tunnel and not self.tunnel.running() and not self._stopping:
                self.error = "El túnel se cayó"
                self.shutdown("el túnel se cayó", final_phase="error")
                return

    # ── apagado ordenado ──
    def shutdown(self, reason: str = "", final_phase: str = "offline") -> None:
        with self._stop_lock:
            if self._stopping:
                return
            self._stopping = True
        self.phase = "stopping"
        self.jobs.stop()          # 1-3: dejar de aceptar, cancelar y matar procesos de descarga
        self._unregister()        # Netlify pasa a OFFLINE
        if self.tunnel:           # 4: cerrar el túnel
            self.tunnel.stop()
        self.phase = final_phase  # 7: estado final
        self.done.set()
        threading.Thread(target=self._close_http, daemon=True).start()

    def _close_http(self) -> None:
        time.sleep(1.5)  # deja que /local/status entregue el estado final
        if self.httpd:
            self.httpd.shutdown()
            self.httpd.server_close()
        self.exit_event.set()

    def status(self) -> dict:
        active, pending = self.jobs.counts()
        up = int(now() - self.online_at) if self.online_at and self.phase == "online" else 0
        return {
            "phase": self.phase, "step": self.step, "error": self.error, "port": self.port, "pid": os.getpid(),
            "tunnel": {"state": self.tunnel.state if self.tunnel else ("disabled" if self.cfg.no_tunnel else "stopped"),
                       "url": self.tunnel.url if self.tunnel else ""},
            "tools": dict(self.tools), "active": active, "pending": pending, "uptime_s": up,
            "public_url": self.tunnel.url if self.tunnel and self.phase == "online" else "",
            "registered": self.registered,
            "child_pids": [p for p in [self.tunnel.proc.pid if self.tunnel and self.tunnel.proc else 0] if p]
                          + [j.proc.pid for j in self.jobs.jobs.values() if j.proc],
        }


def pid_alive(pid: int) -> bool:
    if pid <= 0:
        return False
    if IS_WINDOWS:
        import ctypes
        k32 = ctypes.windll.kernel32
        handle = k32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not handle:
            return False
        code = ctypes.c_ulong()
        ok = k32.GetExitCodeProcess(handle, ctypes.byref(code))
        k32.CloseHandle(handle)
        return bool(ok) and code.value == 259  # STILL_ACTIVE
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def make_handler(bridge: Bridge):
    cfg = bridge.cfg

    class Handler(BaseHTTPRequestHandler):
        server_version = "IkersBridge"
        protocol_version = "HTTP/1.1"

        def log_message(self, *_args) -> None:  # sin ruido en consola
            pass

        # ── respuestas ──
        def send_json(self, code: int, body: dict) -> None:
            data = json.dumps(body, ensure_ascii=False).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)

        def read_body(self) -> bytes | None:
            n = int(self.headers.get("Content-Length") or 0)
            if n > 16384:
                self.close_connection = True  # el cuerpo sin leer estropearía la siguiente petición
                self.send_json(413, {"error": "Cuerpo demasiado grande"})
                return None
            return self.rfile.read(n) if n else b""

        # ── rutas ──
        def do_GET(self) -> None:
            self.route("GET")

        def do_POST(self) -> None:
            self.route("POST")

        def do_DELETE(self) -> None:
            self.route("DELETE")

        def route(self, method: str) -> None:
            try:
                body = self.read_body()
                if body is None:
                    return
                path = urlsplit(self.path).path
                if path.startswith("/local/"):
                    return self.local(method, path)
                if path.startswith("/bridge/"):
                    # Lo que llega por el túnel debe venir firmado por Netlify.
                    if not verify(cfg.bridge_secret, method, self.path, body, self.headers, bridge.replay):
                        return self.send_json(401, {"error": "Firma no válida"})
                    return self.bridge(method, path, body)
                self.send_json(404, {"error": "No existe"})
            except (BrokenPipeError, ConnectionResetError):
                pass
            except Exception as e:  # noqa: BLE001
                try:
                    self.send_json(500, {"error": f"Error interno: {type(e).__name__}"})
                except OSError:
                    pass

        def local(self, method: str, path: str) -> None:
            # Solo el reproductor (con su token) y nunca a través del túnel.
            via_tunnel = any(h in self.headers for h in ("Cf-Connecting-Ip", "Cf-Ray", "X-Forwarded-For"))
            token = self.headers.get("X-Local-Token", "")
            if via_tunnel or not hmac.compare_digest(token.encode(), cfg.local_token.encode()):
                return self.send_json(403, {"error": "Prohibido"})
            if method == "GET" and path == "/local/status":
                return self.send_json(200, bridge.status())
            if method == "POST" and path == "/local/shutdown":
                threading.Thread(target=bridge.shutdown, args=("parada manual",), daemon=True).start()
                return self.send_json(202, {"phase": "stopping"})
            self.send_json(404, {"error": "No existe"})

        def bridge(self, method: str, path: str, body: bytes) -> None:
            parts = path.strip("/").split("/")[1:]  # sin "bridge"
            if method == "GET" and parts == ["health"]:
                return self.send_json(200, {"ok": True, "phase": bridge.phase, "tools": bridge.tools,
                                            "active": bridge.jobs.counts()[0], "pending": bridge.jobs.counts()[1]})
            if bridge.phase != "online" and not (bridge.phase == "starting" and parts == ["health"]):
                return self.send_json(503, {"status": "offline", "error": "Download server is currently offline"})
            if method == "GET" and parts == ["search"]:
                q = dict(parse_qsl(urlsplit(self.path).query)).get("q", "").strip()
                if not 1 <= len(q) <= 100 or any(ord(c) < 32 for c in q):
                    return self.send_json(400, {"error": "Escribe entre 1 y 100 caracteres"})
                if not bridge.search_gate.acquire(blocking=False):
                    return self.send_json(429, {"error": "Ya hay una búsqueda en curso"})
                try:
                    return self.send_json(200, {"results": bridge.jobs.engines.search(q)})
                except FileNotFoundError as e:
                    return self.send_json(501, {"error": str(e)})
                except TimeoutError as e:
                    return self.send_json(504, {"error": str(e)})
                except RuntimeError as e:
                    return self.send_json(502, {"error": str(e)})
                finally:
                    bridge.search_gate.release()
            if method == "POST" and parts == ["jobs"]:
                try:
                    data = json.loads(body or b"{}")
                    engine, url = detect(str(data.get("url", "")))
                    if data.get("engine") and data["engine"] != engine:
                        raise ValueError("La dirección no corresponde al motor indicado")
                    job = bridge.jobs.submit(engine, url)
                except ValueError as e:
                    return self.send_json(400, {"error": str(e)})
                except OverflowError as e:
                    return self.send_json(429, {"error": str(e)})
                except BufferError as e:
                    return self.send_json(507, {"error": str(e)})
                except PermissionError as e:
                    return self.send_json(503, {"status": "offline", "error": str(e)})
                return self.send_json(202, job.public())
            if len(parts) >= 2 and parts[0] == "jobs":
                job = bridge.jobs.get(parts[1])
                if job is None:
                    return self.send_json(404, {"error": "Trabajo no encontrado"})
                if method == "GET" and len(parts) == 2:
                    return self.send_json(200, job.public())
                if method == "DELETE" and len(parts) == 2:
                    bridge.jobs.cancel(job)
                    return self.send_json(200, job.public())
                if method == "GET" and len(parts) == 3 and parts[2] == "file":
                    return self.send_file(job)
            self.send_json(404, {"error": "No existe"})

        def send_file(self, job: Job) -> None:
            if job.status != COMPLETED:
                return self.send_json(409, {"error": "El trabajo aún no ha terminado"})
            q = urlsplit(self.path).query
            idx = dict(kv.split("=", 1) for kv in q.split("&") if "=" in kv).get("index", "0")
            if not idx.isdigit() or int(idx) >= len(job.files):
                return self.send_json(404, {"error": "Archivo no encontrado"})
            f = job.files[int(idx)]
            root = cfg.download_dir.resolve()
            try:
                real = f.resolve(strict=True)
                real.relative_to(root)  # nunca fuera de la carpeta de descargas
            except (OSError, ValueError):
                return self.send_json(404, {"error": "Archivo no encontrado"})
            size = real.stat().st_size
            start, end = 0, size - 1
            partial = False
            m = re.fullmatch(r"bytes=(\d+)-(\d*)", (self.headers.get("Range") or "").strip())
            if m:  # trozos: el cliente baja el MP3 por partes y reanuda si la red se corta
                start = int(m.group(1))
                if start >= size:
                    self.send_response(416)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                end = min(int(m.group(2)), size - 1) if m.group(2) else size - 1
                partial = True
            length = end - start + 1
            self.send_response(206 if partial else 200)
            self.send_header("Content-Type", "audio/mpeg")
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(length))
            if partial:
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            self.send_header("Content-Disposition", "attachment; filename*=UTF-8''" + urllib.request.quote(real.name))
            self.end_headers()
            with open(real, "rb") as fh:  # en trozos: nunca se carga el MP3 entero en memoria
                fh.seek(start)
                left = length
                while left > 0 and (chunk := fh.read(min(64 * 1024, left))):
                    self.wfile.write(chunk)
                    left -= len(chunk)

    return Handler


# ───────────────────────────── Programa principal ─────────────────────────────


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--port", type=int, default=0, help="0 = elegir uno libre")
    ap.add_argument("--parent-pid", type=int, default=0, help="se apaga si este proceso desaparece")
    args = ap.parse_args(argv)
    cfg = Config()
    problems = cfg.problems()
    if problems:
        print("Configuración incompleta: " + "; ".join(problems), file=sys.stderr)
        return 2
    bridge = Bridge(cfg, args.parent_pid)
    bridge.start(args.port)
    print(f"PORT={bridge.port}", flush=True)  # el reproductor lee esta línea
    for sig in (signal.SIGINT, signal.SIGTERM):
        try:
            signal.signal(sig, lambda *_: threading.Thread(target=bridge.shutdown, args=("señal",), daemon=True).start())
        except (ValueError, OSError):
            pass
    bridge.exit_event.wait()
    return 0 if bridge.phase == "offline" else 1


if __name__ == "__main__":
    sys.exit(main())
