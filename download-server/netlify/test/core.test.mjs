import test from "node:test";
import assert from "node:assert/strict";
import { createApi, detect, sign, OFFLINE_BODY } from "../lib/core.mjs";

const KEY = "k".repeat(30), SECRET = "s".repeat(40), REG = "r".repeat(30);
const SP = "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M";
const TUNNEL = "https://abc-def.trycloudflare.com";

function make({ fetchImpl, state } = {}) {
  const mem = new Map(state ? [["server", state]] : []);
  const calls = [];
  const env = (n) => ({ API_KEYS: `otra-clave-de-prueba-123456, ${KEY}`, BRIDGE_SECRET: SECRET, REGISTER_KEY: REG })[n];
  const api = createApi({ env, store: { get: async (k) => mem.get(k), set: async (k, v) => void mem.set(k, v) },
    fetch: async (url, init) => { calls.push({ url, init }); return fetchImpl(url, init); }, now: () => 1000 });
  return { api, mem, calls };
}
const req = (path, { method = "GET", key = KEY, body, headers = {} } = {}) =>
  new Request("https://x.netlify.app" + path, { method, headers: { ...(key ? { Authorization: `Bearer ${key}` } : {}), ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
const online = { status: "online", url: TUNNEL, tools: {} };
const jres = (status, body) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

test("detect valida y normaliza", () => {
  assert.deepEqual(detect(SP + "?si=1"), ["spotify", SP]);
  assert.equal(detect("https://music.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf")[0], "youtube-music");
  assert.equal(detect("https://youtu.be/dQw4w9WgXcQ?si=abc")[1], "https://music.youtube.com/watch?v=dQw4w9WgXcQ");
  assert.throws(() => detect("https://youtu.be/corto"));
  for (const bad of ["", "-h", "file:///etc/passwd", SP + " --x", "https://open.spotify.com.evil.com/playlist/37i9dQZF1DXcBWIGoYBM5M", "https://music.youtube.com/playlist?list=RDCLAK5uy_abcdefghij"])
    assert.throws(() => detect(bad), bad);
});

test("sin API key o con una mala: 401, también en /health", async () => {
  const { api } = make({ fetchImpl: () => assert.fail("no debe llamar al PC") });
  for (const p of ["/api/health", "/api/server/status", "/api/jobs/0123456789abcdef"]) {
    assert.equal((await api(req(p, { key: null }))).status, 401);
    assert.equal((await api(req(p, { key: "mala-mala-mala-mala-mala-mala" }))).status, 401);
  }
  assert.equal((await api(req("/api/health", { key: null, headers: { "X-Api-Key": KEY } }))).status, 200);
});

test("PC apagado: 503 con el cuerpo exacto y sin llamar al PC", async () => {
  const { api } = make({ fetchImpl: () => assert.fail("no debe intentar conectar") });
  const r = await api(req("/api/download/spotify", { method: "POST", body: { url: SP } }));
  assert.equal(r.status, 503);
  assert.deepEqual(await r.json(), OFFLINE_BODY);
  assert.equal((await api(req("/api/jobs/0123456789abcdef"))).status, 503);
  const st = await (await api(req("/api/server/status"))).json();
  assert.equal(st.status, "offline");
  assert.equal((await (await api(req("/api/health"))).json()).server, "offline");
});

test("crear trabajo: valida, firma y reenvía", async () => {
  const { api, calls } = make({ state: online, fetchImpl: async () => jres(202, { id: "0123456789abcdef", status: "QUEUED" }) });
  const bad = await api(req("/api/download/spotify", { method: "POST", body: { url: "https://evil.example/x" } }));
  assert.equal(bad.status, 400);
  const mismatch = await api(req("/api/download/youtube-music", { method: "POST", body: { url: SP } }));
  assert.equal(mismatch.status, 400);
  assert.equal(calls.length, 0);
  const ok = await api(req("/api/download/spotify", { method: "POST", body: { url: SP + "?si=zz" } }));
  assert.equal(ok.status, 202);
  assert.equal(calls.length, 1);
  const { url, init } = calls[0];
  assert.equal(url, TUNNEL + "/bridge/jobs");
  assert.deepEqual(JSON.parse(init.body), { engine: "spotify", url: SP });
  const h = init.headers;
  const expect = sign(SECRET, "POST", "/bridge/jobs", init.body, Number(h["X-Bridge-Timestamp"]), h["X-Bridge-Nonce"]);
  assert.equal(h["X-Bridge-Signature"], expect["X-Bridge-Signature"]);
  assert.ok(!JSON.stringify(h).includes(KEY), "la API key de los clientes no viaja al PC");
});

test("un fallo suelto del túnel no apaga el servicio; una racha sí", async () => {
  const { api, mem } = make({ state: online, fetchImpl: async () => { throw new Error("boom"); } });
  for (let i = 1; i <= 3; i++) {
    assert.equal((await api(req("/api/jobs/0123456789abcdef"))).status, 503);
    assert.equal(mem.get("server").status, "online", `fallo ${i}: sigue online`);
  }
  assert.equal((await api(req("/api/jobs/0123456789abcdef"))).status, 503);
  assert.equal(mem.get("server").status, "offline");
  const { api: api2, mem: mem2 } = make({ state: online, fetchImpl: async () => new Response("", { status: 530 }) });
  for (let i = 0; i < 4; i++) assert.equal((await api2(req("/api/jobs/0123456789abcdef"))).status, 503);
  assert.equal(mem2.get("server").status, "offline");
});

test("tras un fallo suelto, una respuesta buena reinicia la racha", async () => {
  let n = 0;
  const { api, mem } = make({ state: online, fetchImpl: async () => { n++; if (n <= 2) throw new Error("boom"); return jres(200, { id: "x", status: "PROCESSING" }); } });
  // GET: se reintenta una vez; el 1.º intento y su reintento fallan (cuenta 1 fallo), el siguiente va bien
  assert.equal((await api(req("/api/jobs/0123456789abcdef"))).status, 503);
  assert.equal(mem.get("server").fails, 1);
  assert.equal((await api(req("/api/jobs/0123456789abcdef"))).status, 200);
  assert.equal(mem.get("server").fails, 0);
  assert.equal(mem.get("server").status, "online");
});

test("un 404 del PC (trabajo inexistente) no apaga el estado", async () => {
  const { api, mem } = make({ state: online, fetchImpl: async () => jres(404, { error: "no existe" }) });
  assert.equal((await api(req("/api/jobs/0123456789abcdef"))).status, 404);
  assert.equal(mem.get("server").status, "online");
});

test("un fallo que termina tarde no pisa un registro nuevo del PC", async () => {
  let release;
  const gate = new Promise((r) => { release = r; });
  const { api, mem } = make({ state: online, fetchImpl: async () => { await gate; throw new Error("boom"); } });
  const pending = api(req("/api/jobs/0123456789abcdef"));
  await new Promise((r) => setTimeout(r, 20));
  mem.set("server", { status: "online", url: "https://nuevo-tunel.trycloudflare.com", since: 99999, tools: {} }); // el PC se registró de nuevo
  release();
  assert.equal((await pending).status, 503);
  const now = mem.get("server");
  assert.equal(now.url, "https://nuevo-tunel.trycloudflare.com");
  assert.ok(!now.fails, "no se anotó el fallo del registro viejo");
});

test("una búsqueda que tarda (timeout) da 504 y no cuenta como fallo del túnel", async () => {
  const { api, mem } = make({ state: online, fetchImpl: async () => { throw new DOMException("timeout", "TimeoutError"); } });
  for (let i = 0; i < 6; i++) assert.equal((await api(req("/api/search/spotify?q=hola"))).status, 504);
  assert.equal(mem.get("server").status, "online");
  assert.ok(!mem.get("server").fails);
});

test("fichero: Range se reenvía al PC y el 206 vuelve con su Content-Range", async () => {
  let sent = null;
  const { api } = make({ state: online, fetchImpl: async (_u, init) => { sent = init.headers.Range; return new Response("abc", { status: 206, headers: { "content-type": "audio/mpeg", "content-length": "3", "content-range": "bytes 0-2/10" } }); } });
  const r = await api(req("/api/jobs/0123456789abcdef/file?index=0", { headers: { Range: "bytes=0-2" } }));
  assert.equal(r.status, 206);
  assert.equal(r.headers.get("content-range"), "bytes 0-2/10");
  assert.equal(sent, "bytes=0-2");
  const bad = await api(req("/api/jobs/0123456789abcdef/file?index=0", { headers: { Range: "bytes=abc" } }));
  assert.equal(bad.status, 400);
});

test("fichero: se reenvía en streaming con sus cabeceras", async () => {
  const { api, calls } = make({ state: online, fetchImpl: async () => new Response("MP3DATA", { status: 200, headers: { "content-type": "audio/mpeg", "content-length": "7" } }) });
  const r = await api(req("/api/jobs/0123456789abcdef/file?index=3"));
  assert.equal(r.status, 200);
  assert.equal(r.headers.get("content-type"), "audio/mpeg");
  assert.equal(await r.text(), "MP3DATA");
  assert.equal(calls[0].url, TUNNEL + "/bridge/jobs/0123456789abcdef/file?index=3");
  assert.equal((await api(req("/api/jobs/0123456789abcdef/file?index=../x"))).status, 400);
  assert.equal((await api(req("/api/jobs/no-es-un-id/file"))).status, 404);
});

test("cancelar: DELETE", async () => {
  const { api, calls } = make({ state: online, fetchImpl: async () => jres(200, { status: "CANCELLED" }) });
  assert.equal((await api(req("/api/jobs/0123456789abcdef", { method: "DELETE" }))).status, 200);
  assert.equal(calls[0].init.method, "DELETE");
});

test("registro: clave propia, URL de trycloudflare y comprobación por callback", async () => {
  const good = { fetchImpl: async () => jres(200, { ok: true, tools: {} }) };
  let { api, mem } = make(good);
  const body = { status: "online", url: TUNNEL, tools: { spotdl: "4.6.0" } };
  assert.equal((await api(req("/api/server/register", { method: "POST", key: null, body }))).status, 401);
  assert.equal((await api(req("/api/server/register", { method: "POST", key: null, body, headers: { "X-Register-Key": KEY } }))).status, 401, "la API key de clientes no sirve");
  for (const url of ["https://evil.com", "http://abc.trycloudflare.com", "https://abc.trycloudflare.com.evil.com", "https://x.trycloudflare.com/ruta"]) {
    const r = await api(req("/api/server/register", { method: "POST", key: null, body: { ...body, url }, headers: { "X-Register-Key": REG } }));
    assert.equal(r.status, 400, url);
  }
  assert.equal(mem.size, 0);
  const ok = await api(req("/api/server/register", { method: "POST", key: null, body, headers: { "X-Register-Key": REG } }));
  assert.equal(ok.status, 200);
  assert.equal(mem.get("server").status, "online");
  assert.equal(mem.get("server").url, TUNNEL);
  const off = await api(req("/api/server/register", { method: "POST", key: null, body: { status: "offline" }, headers: { "X-Register-Key": REG } }));
  assert.equal(off.status, 200);
  assert.equal(mem.get("server").status, "offline");
  ({ api, mem } = make({ fetchImpl: async () => jres(530, {}) }));
  const fail = await api(req("/api/server/register", { method: "POST", key: null, body, headers: { "X-Register-Key": REG } }));
  assert.equal(fail.status, 502);
  assert.equal(mem.size, 0, "si Netlify no llega al PC no se publica ONLINE");
});

test("cuerpo enorme o JSON roto", async () => {
  const { api } = make({ state: online, fetchImpl: () => assert.fail() });
  assert.equal((await api(req("/api/download/spotify", { method: "POST", body: { url: "x".repeat(20000) } }))).status, 413);
  const r = await api(new Request("https://x.netlify.app/api/download/spotify", { method: "POST", headers: { Authorization: `Bearer ${KEY}` }, body: "{no" }));
  assert.equal(r.status, 400);
});

test("búsqueda: valida, firma con la consulta y reenvía", async () => {
  const { api, calls } = make({ state: online, fetchImpl: async () => jres(200, { results: [{ id: "4PTG3Z6ehGkBFwjybzWkR8", title: "A" }] }) });
  assert.equal((await api(req("/api/search/spotify?q="))).status, 400);
  assert.equal((await api(req("/api/search/spotify?q=" + "a".repeat(101)))).status, 400);
  assert.equal((await api(req("/api/search/spotify?q=x", { key: null }))).status, 401);
  assert.equal(calls.length, 0);
  const r = await api(req("/api/search/spotify?q=" + encodeURIComponent("rick & roll ñ")));
  assert.equal(r.status, 200);
  const path = "/bridge/search?q=" + encodeURIComponent("rick & roll ñ");
  assert.equal(calls[0].url, TUNNEL + path);
  const h = calls[0].init.headers;
  assert.equal(h["X-Bridge-Signature"], sign(SECRET, "GET", path, "", Number(h["X-Bridge-Timestamp"]), h["X-Bridge-Nonce"])["X-Bridge-Signature"]);
});

test("búsqueda con el PC apagado: 503", async () => {
  const { api } = make({ fetchImpl: () => assert.fail() });
  assert.equal((await api(req("/api/search/spotify?q=hola"))).status, 503);
});
