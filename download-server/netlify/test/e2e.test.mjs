// Prueba de extremo a extremo: la función de Netlify (en memoria) habla con el puente real (server.py) en local.
import test from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, chmodSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { createApi } from "../lib/core.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SERVER = join(here, "..", "..", "local", "server.py");
const KEY = "k".repeat(30), SECRET = "s".repeat(40), REG = "r".repeat(30), TOKEN = "t".repeat(32);
const SP = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
const skip = process.platform === "win32" ? "scripts sh" : false;

test("flujo completo Netlify → puente → ficheros", { skip }, async (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "e2e-"));
  const tools = join(tmp, "tools"); mkdirSync(tools);
  const sh = (n, body) => { writeFileSync(join(tools, n), "#!/bin/sh\n" + body + "\n"); chmodSync(join(tools, n), 0o755); };
  sh("spotdl", `case "$1" in --version) echo 4.6.0;; save) while [ $# -gt 0 ]; do [ "$1" = "--save-file" ] && f="$2"; shift; done; echo '[{"name":"A","list_name":"Lista"},{"name":"B","list_name":"Lista"}]' > "$f";; download) printf aaa > "1 - A.mp3"; printf bbbbb > "2 - B.mp3";; esac`);
  sh("spotsearch", `echo '[{"id":"4PTG3Z6ehGkBFwjybzWkR8","title":"Uno","artist":"Ana","album":"Disco","duration_ms":1000}]'`);
  sh("yubal", "echo yubal 0.11.0"); sh("ffmpeg", "echo ffmpeg version 7");
  const env = { ...process.env, BRIDGE_SECRET: SECRET, REGISTER_KEY: REG, LOCAL_TOKEN: TOKEN, NETLIFY_URL: "https://x.netlify.app",
    DOWNLOAD_DIR: join(tmp, "dl"), TOOLS_DIR: tools, NO_TUNNEL: "1", NO_REGISTER: "1" };
  const child = spawn("python3", ["-I", SERVER], { env, stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => child.kill("SIGKILL"));
  const port = await new Promise((res, rej) => {
    let buf = ""; const timer = setTimeout(() => rej(new Error("sin PORT")), 15000);
    child.stdout.on("data", (d) => { buf += d; const m = /PORT=(\d+)/.exec(buf); if (m) { clearTimeout(timer); res(Number(m[1])); } });
    child.on("exit", (c) => rej(new Error("el puente salió " + c)));
  });
  const base = `http://127.0.0.1:${port}`;
  const mem = new Map();
  const api = createApi({ env: (n) => ({ API_KEYS: KEY, BRIDGE_SECRET: SECRET, REGISTER_KEY: REG })[n],
    store: { get: async (k) => mem.get(k), set: async (k, v) => void mem.set(k, v) }, allowLocalTunnel: true });
  const call = (path, { method = "GET", body, headers = {} } = {}) => api(new Request("https://x.netlify.app" + path,
    { method, headers: { Authorization: `Bearer ${KEY}`, ...headers }, body: body === undefined ? undefined : JSON.stringify(body) }));

  // Antes de registrarse: offline
  assert.equal((await call("/api/download/spotify", { method: "POST", body: { url: SP } })).status, 503);

  // El PC se registra y Netlify lo comprueba con una petición firmada
  const reg = await call("/api/server/register", { method: "POST", headers: { "X-Register-Key": REG, Authorization: "" }, body: { status: "online", url: base, tools: { spotdl: "4.6.0" } } });
  assert.equal(reg.status, 200, await reg.clone().text());
  const st = await (await call("/api/server/status")).json();
  assert.equal(st.status, "online");

  const found = await call("/api/search/spotify?q=" + encodeURIComponent("uno ana"));
  assert.equal(found.status, 200);
  assert.equal((await found.json()).results[0].url, "https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8");

  const created = await call("/api/download/spotify", { method: "POST", body: { url: SP } });
  assert.equal(created.status, 202);
  const { id } = await created.json();
  let job;
  for (let i = 0; i < 60; i++) {
    job = await (await call(`/api/jobs/${id}`)).json();
    if (["COMPLETED", "FAILED", "CANCELLED"].includes(job.status)) break;
    await new Promise((r) => setTimeout(r, 300));
  }
  assert.equal(job.status, "COMPLETED", JSON.stringify(job));
  assert.deepEqual(job.files.map((f) => f.name), ["1 - A.mp3", "2 - B.mp3"]);
  const f1 = await call(`/api/jobs/${id}/file?index=1`);
  assert.equal(f1.status, 200);
  assert.equal(await f1.text(), "bbbbb");

  // STOP: el puente se apaga solo y Netlify queda offline
  const down = await fetch(base + "/local/shutdown", { method: "POST", headers: { "X-Local-Token": TOKEN } });
  assert.equal(down.status, 202);
  const code = await new Promise((r) => (child.exitCode !== null ? r(child.exitCode) : child.on("exit", r)));
  assert.equal(code, 0, "salida limpia");
  // Sin PC, cada petición da 503; tras una racha de fallos Netlify lo da por apagado
  // (con DETENER, la app lo avisa de inmediato con /api/server/register offline).
  for (let i = 0; i < 4; i++) assert.equal((await call(`/api/jobs/${id}`)).status, 503);
  assert.equal(mem.get("server").status, "offline");
});
