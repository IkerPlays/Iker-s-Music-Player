"""Pruebas del puente local con herramientas simuladas (Linux/macOS). Ejecutar: python -m unittest -v"""
import http.client
import json
import os
import stat
import sys
import tempfile
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import server as srv  # noqa: E402

SECRET, TOKEN = "s" * 40, "t" * 32
SP = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"
YT = "https://music.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf"


class Detect(unittest.TestCase):
    def test_valid(self):
        self.assertEqual(srv.detect(SP + "?si=abc"), ("spotify", SP))
        self.assertEqual(srv.detect("spotify:album:37i9dQZF1DXcBWIGoYBM5M")[0], "spotify")
        self.assertEqual(srv.detect("https://www.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf&si=1"), ("youtube-music", YT))
        self.assertEqual(srv.detect("https://music.youtube.com/watch?v=dQw4w9WgXcQ")[1], "https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        self.assertEqual(srv.detect("https://youtu.be/dQw4w9WgXcQ?si=abc")[1], "https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        self.assertEqual(srv.detect("https://youtu.be/dQw4w9WgXcQ?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf"), ("youtube-music", YT))

    def test_invalid(self):
        for bad in ["", "hola", "-h", "file:///etc/passwd", SP + " --output /etc", "https://open.spotify.com.evil.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
                    "https://music.youtube.com/playlist?list=RDCLAK5uy_abcdefghij", "https://open.spotify.com/artist/37i9dQZF1DXcBWIGoYBM5M", "x" * 500]:
            with self.assertRaises(ValueError, msg=bad):
                srv.detect(bad)


class Signing(unittest.TestCase):
    def test_roundtrip_tamper_expiry_replay(self):
        rc = srv.ReplayCache()
        h = srv.sign(SECRET, "POST", "/bridge/jobs", b'{"a":1}')
        self.assertTrue(srv.verify(SECRET, "POST", "/bridge/jobs", b'{"a":1}', h, rc))
        self.assertFalse(srv.verify(SECRET, "POST", "/bridge/jobs", b'{"a":1}', h, rc), "replay")
        h2 = srv.sign(SECRET, "POST", "/bridge/jobs", b'{"a":1}', int(time.time()) - 1)
        h3 = srv.sign(SECRET, "POST", "/bridge/jobs", b'{"a":1}', int(time.time()) - 1)
        self.assertNotEqual(h2["X-Bridge-Nonce"], h3["X-Bridge-Nonce"], "dos peticiones iguales no deben compartir firma")
        both = srv.ReplayCache()
        self.assertTrue(srv.verify(SECRET, "POST", "/bridge/jobs", b'{"a":1}', h2, both))
        self.assertTrue(srv.verify(SECRET, "POST", "/bridge/jobs", b'{"a":1}', h3, both), "misma petición, otro nonce: válida")
        self.assertFalse(srv.verify(SECRET, "POST", "/bridge/jobs", b'{"a":2}', h2, srv.ReplayCache()), "cuerpo cambiado")
        self.assertFalse(srv.verify(SECRET, "GET", "/bridge/jobs", b'{"a":1}', h2, srv.ReplayCache()), "método cambiado")
        old = srv.sign(SECRET, "GET", "/bridge/health", b"", int(time.time()) - 500)
        self.assertFalse(srv.verify(SECRET, "GET", "/bridge/health", b"", old, srv.ReplayCache()), "caducada")
        self.assertFalse(srv.verify("otra" * 10, "POST", "/bridge/jobs", b'{"a":1}', h2, srv.ReplayCache()), "otro secreto")


def script(path: Path, body: str) -> None:
    path.write_text("#!/bin/sh\n" + body + "\n")
    path.chmod(path.stat().st_mode | stat.S_IEXEC)


@unittest.skipIf(os.name == "nt", "las herramientas simuladas son scripts sh")
class Flow(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="bridge-test-"))
        tools, self.dl = self.tmp / "tools", self.tmp / "dl"
        tools.mkdir()
        script(tools / "spotdl", '''case "$1" in
 --version) echo 4.6.0; exit 0;;
 save) while [ $# -gt 0 ]; do [ "$1" = "--save-file" ] && f="$2"; shift; done
   echo '[{"name":"A","list_name":"Lista: X"},{"name":"B","list_name":"Lista: X"}]' > "$f";;
 download) [ -n "$FAKE_SLEEP" ] && sleep $FAKE_SLEEP; printf abc > "2 - B.mp3"; printf defgh > "1 - A.mp3";;
esac''')
        script(tools / "yubal", '''case "$1" in
 version) echo yubal 0.11.0;;
 meta) echo "INFO x"; echo '[{"title":"Uno","album":"Disco"},{"title":"Dos","album":"Disco"}]';;
 download) mkdir -p "$3/Art/2020 - Disco" "$3/_Playlists"; printf u > "$3/Art/2020 - Disco/01 - Uno.mp3"; printf d > "$3/Art/2020 - Disco/02 - Dos.mp3"
   printf '#EXTM3U\\n../Art/2020 - Disco/02 - Dos.mp3\\n../Art/2020 - Disco/01 - Uno.mp3\\n' > "$3/_Playlists/Mi lista yt.m3u";;
esac''')
        script(tools / "ffmpeg", 'echo ffmpeg version 7; exit 0')
        os.environ.update({"BRIDGE_SECRET": SECRET, "LOCAL_TOKEN": TOKEN, "DOWNLOAD_DIR": str(self.dl),
                           "TOOLS_DIR": str(tools), "NO_TUNNEL": "1", "NO_REGISTER": "1", "MAX_JOBS": "1", "MAX_QUEUE": "2"})
        os.environ.pop("FAKE_SLEEP", None)
        self.cfg = srv.Config()
        self.bridge = srv.Bridge(self.cfg)
        self.bridge.start(0)
        self.wait_phase("online")

    def tearDown(self):
        self.bridge.shutdown("test")
        self.bridge.exit_event.wait(10)
        os.environ.pop("FAKE_SLEEP", None)

    def wait_phase(self, phase, timeout=20):
        end = time.time() + timeout
        while time.time() < end:
            if self.bridge.phase == phase:
                return
            time.sleep(0.1)
        self.fail(f"fase {self.bridge.phase} ({self.bridge.error}), esperaba {phase}")

    def call(self, method, path, body=None, signed=True, headers=None):
        raw = json.dumps(body).encode() if body is not None else b""
        h = dict(headers or {})
        if signed:
            h.update(srv.sign(SECRET, method, path, raw))
        c = http.client.HTTPConnection("127.0.0.1", self.bridge.port, timeout=15)
        c.request(method, path, body=raw or None, headers=h)
        r = c.getresponse()
        data = r.read()
        c.close()
        try:
            return r.status, json.loads(data)
        except ValueError:
            return r.status, data

    def wait_job(self, job_id, want=("COMPLETED", "FAILED", "CANCELLED"), timeout=30):
        end = time.time() + timeout
        while time.time() < end:
            _, j = self.call("GET", f"/bridge/jobs/{job_id}")
            if j["status"] in want:
                return j
            time.sleep(0.3)
        self.fail("el trabajo no terminó")

    def test_unsigned_and_local_auth(self):
        self.assertEqual(self.call("GET", "/bridge/health", signed=False)[0], 401)
        self.assertEqual(self.call("POST", "/bridge/jobs", {"url": SP}, signed=False)[0], 401)
        self.assertEqual(self.call("GET", "/local/status", signed=False)[0], 403)
        ok = self.call("GET", "/local/status", signed=False, headers={"X-Local-Token": TOKEN})
        self.assertEqual((ok[0], ok[1]["phase"]), (200, "online"))
        via_tunnel = self.call("GET", "/local/status", signed=False, headers={"X-Local-Token": TOKEN, "Cf-Ray": "abc"})
        self.assertEqual(via_tunnel[0], 403, "/local no debe servirse por el túnel")

    def test_spotify_job_and_file_streaming(self):
        code, job = self.call("POST", "/bridge/jobs", {"engine": "spotify", "url": SP + "?si=x"})
        self.assertEqual(code, 202)
        done = self.wait_job(job["id"])
        self.assertEqual(done["status"], "COMPLETED", done)
        self.assertEqual((done["name"], done["total"], done["processed"], done["pending"], done["progress"]), ("Lista: X", 2, 2, 0, 100))
        self.assertEqual([f["name"] for f in done["files"]], ["1 - A.mp3", "2 - B.mp3"])
        self.assertTrue(done["path"].startswith(str(self.dl)) and done["started_at"] and done["finished_at"])
        code, data = self.call("GET", f"/bridge/jobs/{job['id']}/file?index=0")
        self.assertEqual((code, data), (200, b"defgh"))
        self.assertEqual(self.call("GET", f"/bridge/jobs/{job['id']}/file?index=9")[0], 404)
        self.assertEqual(self.call("GET", f"/bridge/jobs/{job['id']}/file?index=../../etc/passwd")[0], 404)
        # Trozos (Range): el cliente baja por partes y reanuda tras un corte
        self.assertEqual(self.call("GET", f"/bridge/jobs/{job['id']}/file?index=0", headers={"Range": "bytes=1-3"}), (206, b"efg"))
        self.assertEqual(self.call("GET", f"/bridge/jobs/{job['id']}/file?index=0", headers={"Range": "bytes=3-"}), (206, b"gh"))
        self.assertEqual(self.call("GET", f"/bridge/jobs/{job['id']}/file?index=0", headers={"Range": "bytes=0-1048575"}), (206, b"defgh"))
        self.assertEqual(self.call("GET", f"/bridge/jobs/{job['id']}/file?index=0", headers={"Range": "bytes=9-"})[0], 416)

    def test_m3u_cannot_point_outside_the_download_folder(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d) / "dl"
            (root / "_Playlists").mkdir(parents=True)
            (root / "A").mkdir()
            (root / "A" / "uno.mp3").write_bytes(b"x")
            (Path(d) / "fuera.mp3").write_bytes(b"x")
            (root / "A" / "nota.txt").write_text("x")
            text = "#EXTM3U\n../A/uno.mp3\n../../fuera.mp3\n../A/nota.txt\n/etc/passwd\n"
            got = srv.parse_m3u(text, root / "_Playlists", root)
            self.assertEqual([p.name for p in got], ["uno.mp3"])

    def test_youtube_job_keeps_m3u_order(self):
        _, job = self.call("POST", "/bridge/jobs", {"engine": "youtube-music", "url": YT})
        done = self.wait_job(job["id"])
        self.assertEqual(done["status"], "COMPLETED", done)
        self.assertEqual((done["name"], [f["name"] for f in done["files"]]), ("Mi lista yt", ["02 - Dos.mp3", "01 - Uno.mp3"]))

    def test_search(self):
        tools = Path(os.environ["TOOLS_DIR"])
        script(tools / "spotsearch", "echo warning x >&2\n"
               "echo '[{\"id\":\"4PTG3Z6ehGkBFwjybzWkR8\",\"title\":\"Never Gonna\",\"artist\":\"Rick\",\"album\":\"Hits\",\"duration_ms\":213000},{\"id\":\"mala\",\"title\":\"x\"}]'")
        from urllib.parse import quote
        code, data = self.call("GET", "/bridge/search?q=" + quote("never gonna"))
        self.assertEqual(code, 200)
        self.assertEqual(data["results"], [{"id": "4PTG3Z6ehGkBFwjybzWkR8", "title": "Never Gonna", "artist": "Rick", "album": "Hits",
                                             "duration_ms": 213000, "url": "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8"}])
        self.assertEqual(self.call("GET", "/bridge/search?q=")[0], 400)
        self.assertEqual(self.call("GET", "/bridge/search?q=" + "a" * 101)[0], 400)
        self.assertEqual(self.call("GET", "/bridge/search?q=x", signed=False)[0], 401)
        (tools / "spotsearch").unlink()
        self.assertEqual(self.call("GET", "/bridge/search?q=x")[0], 501)

    def test_validation_and_engine_mismatch(self):
        self.assertEqual(self.call("POST", "/bridge/jobs", {"url": "https://evil.example/x"})[0], 400)
        self.assertEqual(self.call("POST", "/bridge/jobs", {"engine": "youtube-music", "url": SP})[0], 400)
        self.assertEqual(self.call("GET", "/bridge/jobs/noexiste")[0], 404)

    def test_queue_limit_and_cancel(self):
        os.environ["FAKE_SLEEP"] = "30"
        other = lambda n: f"https://open.spotify.com/playlist/{n * 22}"
        _, a = self.call("POST", "/bridge/jobs", {"url": SP})
        self.wait_job(a["id"], want=("PROCESSING",))
        _, b = self.call("POST", "/bridge/jobs", {"url": other("B")})
        _, c = self.call("POST", "/bridge/jobs", {"url": other("C")})
        self.assertEqual(self.call("POST", "/bridge/jobs", {"url": other("D")})[0], 429, "la cola está llena")
        # La misma lista otra vez (en marcha o en cola) no crea un trabajo nuevo: se comparte
        self.assertEqual(self.call("POST", "/bridge/jobs", {"url": SP})[1]["id"], a["id"])
        self.assertEqual(self.call("POST", "/bridge/jobs", {"url": other("C")})[1]["id"], c["id"])
        st = self.call("GET", "/local/status", signed=False, headers={"X-Local-Token": TOKEN})[1]
        self.assertEqual((st["active"], st["pending"]), (1, 2))
        self.assertEqual(self.call("DELETE", f"/bridge/jobs/{b['id']}")[1]["status"], "CANCELLED")
        t = time.time()
        self.call("DELETE", f"/bridge/jobs/{a['id']}")
        self.assertEqual(self.wait_job(a["id"])["status"], "CANCELLED")
        self.assertLess(time.time() - t, 10, "cancelar debe matar el proceso, no esperar los 30 s")

    def test_friendly_explanations_for_common_failures(self):
        ex = srv.Engines.explain
        self.assertIn("limitando", ex(["HTTP 429 Too Many Requests"], "x"))
        self.assertIn("privada", ex(["spotipy.exceptions: 404 Client Error"], "x"))
        self.assertIn("cookies", ex(["Sign in to confirm you're not a bot"], "x"))
        self.assertEqual(ex(["algo raro"], "falló"), "falló (algo raro)")

    def test_refuses_new_jobs_when_the_disk_is_almost_full(self):
        self.cfg.min_free_mb = 10 ** 12  # más de lo que cualquier disco tiene libre
        code, body = self.call("POST", "/bridge/jobs", {"url": SP})
        self.assertEqual(code, 507)
        self.assertIn("espacio", body["error"])

    def test_youtube_music_refused_when_yubal_is_missing(self):
        self.cfg.optional_tools = {"yubal"}
        self.cfg.tools_dir = Path(tempfile.mkdtemp())  # sin yubal propio
        orig = srv.shutil.which
        srv.shutil.which = lambda n: None
        try:
            code, body = self.call("POST", "/bridge/jobs", {"url": YT})
        finally:
            srv.shutil.which = orig
        self.assertEqual(code, 400)
        self.assertIn("Yubal", body["error"])

    def test_stop_cancels_everything_and_goes_offline(self):
        os.environ["FAKE_SLEEP"] = "30"
        _, a = self.call("POST", "/bridge/jobs", {"url": SP})
        self.wait_job(a["id"], want=("PROCESSING",))
        _, b = self.call("POST", "/bridge/jobs", {"url": SP})
        pids = self.call("GET", "/local/status", signed=False, headers={"X-Local-Token": TOKEN})[1]["child_pids"]
        self.assertTrue(pids)
        code, _ = self.call("POST", "/local/shutdown", signed=False, headers={"X-Local-Token": TOKEN})
        self.assertEqual(code, 202)
        self.wait_phase("offline")
        self.assertEqual(self.bridge.jobs.get(a["id"]).status, "CANCELLED")
        self.assertEqual(self.bridge.jobs.get(b["id"]).status, "CANCELLED")
        self.assertTrue(self.bridge.exit_event.wait(10), "el servidor debe cerrarse solo")
        time.sleep(0.5)
        for pid in pids:
            self.assertFalse(srv.pid_alive(pid), f"queda vivo el proceso {pid}")
        with self.assertRaises(OSError):
            http.client.HTTPConnection("127.0.0.1", self.bridge.port, timeout=2).request("GET", "/bridge/health")


class Config_(unittest.TestCase):
    def test_problems(self):
        self.assertTrue(srv.Config({}).problems())
        ok = srv.Config({"BRIDGE_SECRET": "a" * 30, "LOCAL_TOKEN": "b" * 20, "NETLIFY_URL": "https://x.netlify.app", "REGISTER_KEY": "c" * 30})
        self.assertEqual(ok.problems(), [])
        self.assertTrue(srv.Config({"BRIDGE_SECRET": "a" * 30, "LOCAL_TOKEN": "b" * 20, "NETLIFY_URL": "http://x", "REGISTER_KEY": "c" * 30}).problems())

    def test_log_goes_to_file_and_never_grows_without_limit(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "s.log"
            os.environ["LOG_FILE"] = str(p)
            try:
                srv.log("hola")
                self.assertIn("hola", p.read_text())
                p.write_text("x" * ((1 << 20) + 5))
                srv.log("otra")
                self.assertEqual(p.read_text().count("otra"), 1)
                self.assertLess(p.stat().st_size, 200)
            finally:
                del os.environ["LOG_FILE"]

    def test_system_tools_and_optional_yubal(self):
        with tempfile.TemporaryDirectory() as d:
            cfg = srv.Config({"TOOLS_DIR": d, "OPTIONAL_TOOLS": "yubal", "SPOTDL_EXTRA": "--yt-dlp-args '--js-runtimes node'"})
            self.assertTrue(cfg.optional("yubal"))
            self.assertFalse(cfg.optional("spotdl"))
            self.assertEqual(cfg.spotdl_extra, ["--yt-dlp-args", "--js-runtimes node"])
            self.assertEqual(cfg.tool("python3").name, "python3")  # sale del PATH del sistema
            self.assertEqual(cfg.tool("noexiste-xyz").parent, Path(d))  # si no está en ningún sitio, la ruta del paquete
            self.assertEqual(srv.Config({"SPOTDL_EXTRA": "'sin cerrar"}).spotdl_extra, [])


if __name__ == "__main__":
    unittest.main()
