// Núcleo de la API. No importa nada de Netlify: recibe sus dependencias, así se puede probar entero.
import { createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto";

export const OFFLINE_BODY = { status: "offline", error: "Download server is currently offline" };
const STATE_KEY = "server";
const BRIDGE_TIMEOUT_MS = 8000;
const MAX_BODY = 16 * 1024;

// ───────────── Direcciones (mismas reglas que la app y el puente) ─────────────
const validId = (v, lo, hi) => v.length >= lo && v.length <= hi && /^[A-Za-z0-9_-]+$/.test(v);

export function detect(raw) {
  const text = String(raw ?? "").trim();
  const bad = new Error("Dirección no válida: usa una playlist, álbum o canción de Spotify o YouTube Music");
  if (!text || /[\s\u0000-\u001f]/.test(text) || text.length > 400) throw bad;
  if (text.startsWith("spotify:")) {
    const p = text.split(":");
    if (p.length === 3 && ["playlist", "album", "track"].includes(p[1]) && validId(p[2], 22, 22)) {
      return ["spotify", `https://open.spotify.com/${p[1]}/${p[2]}`];
    }
    throw bad;
  }
  const m = /^https?:\/\/([^/?#]+)\/?([^?#]*)(?:\?([^#]*))?(?:#.*)?$/.exec(text);
  if (!m) throw bad;
  const host = m[1].toLowerCase();
  const path = m[2].replace(/^\/+|\/+$/g, "");
  const params = Object.fromEntries((m[3] ?? "").split("&").filter((kv) => kv.includes("=")).map((kv) => [kv.slice(0, kv.indexOf("=")), kv.slice(kv.indexOf("=") + 1)]));
  if (host === "open.spotify.com") {
    let parts = path.split("/");
    if (parts[0]?.startsWith("intl-")) parts = parts.slice(1);
    if (parts.length === 2 && ["playlist", "album", "track"].includes(parts[0]) && validId(parts[1], 22, 22)) {
      return ["spotify", `https://open.spotify.com/${parts[0]}/${parts[1]}`];
    }
    throw bad;
  }
  if (host === "youtu.be") {
    const vid = path.split("/")[0];
    if (validId(vid, 11, 11)) {
      const list = params.list ?? "";
      if (validId(list, 10, 64) && !list.startsWith("RD")) return ["youtube-music", `https://music.youtube.com/playlist?list=${list}`];
      return ["youtube-music", `https://music.youtube.com/watch?v=${vid}`];
    }
    throw bad;
  }
  if (["music.youtube.com", "www.youtube.com", "youtube.com", "m.youtube.com"].includes(host)) {
    const list = params.list ?? "";
    const video = params.v ?? "";
    if ((path === "playlist" || path === "watch") && validId(list, 10, 64) && !list.startsWith("RD")) {
      return ["youtube-music", `https://music.youtube.com/playlist?list=${list}`];
    }
    if (path === "watch" && validId(video, 11, 11)) return ["youtube-music", `https://music.youtube.com/watch?v=${video}`];
  }
  throw bad;
}

// ───────────── Firma de las peticiones hacia el PC ─────────────
export function sign(secret, method, pathWithQuery, body = "", ts = Math.floor(Date.now() / 1000), nonce = randomBytes(16).toString("hex")) {
  const digest = createHash("sha256").update(body).digest("hex");
  const mac = createHmac("sha256", secret).update(`${ts}.${nonce}.${method.toUpperCase()}.${pathWithQuery}.${digest}`).digest("hex");
  return { "X-Bridge-Timestamp": String(ts), "X-Bridge-Nonce": nonce, "X-Bridge-Signature": mac };
}

const sha = (s) => createHash("sha256").update(String(s)).digest();
const safeEqual = (a, b) => timingSafeEqual(sha(a), sha(b));

const json = (status, body, extra = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json; charset=utf-8", "Cache-Control": "no-store", ...extra } });

const TUNNEL_URL = /^https:\/\/[a-z0-9][a-z0-9-]{0,62}\.trycloudflare\.com$/;

/**
 * deps: { env(name), store:{get(key),set(key,value)}, fetch, now(), allowLocalTunnel? }
 * `allowLocalTunnel` es solo para las pruebas: permite http://127.0.0.1 como «túnel».
 */
export function createApi(deps) {
  const { env, store, fetch: doFetch = fetch, now = () => Date.now(), allowLocalTunnel = false } = deps;

  const apiKeys = () => (env("API_KEYS") ?? "").split(",").map((k) => k.trim()).filter((k) => k.length >= 24);
  const authorized = (req) => {
    const header = req.headers.get("authorization") ?? "";
    const given = header.startsWith("Bearer ") ? header.slice(7).trim() : (req.headers.get("x-api-key") ?? "").trim();
    if (!given) return false;
    let ok = false;
    for (const k of apiKeys()) ok = safeEqual(given, k) || ok; // se recorren todas: sin cortar antes
    return ok;
  };
  const registerAllowed = (req) => {
    const key = env("REGISTER_KEY") ?? "";
    return key.length >= 24 && safeEqual(req.headers.get("x-register-key") ?? "", key);
  };
  const secret = () => env("BRIDGE_SECRET") ?? "";
  const tunnelOk = (url) => TUNNEL_URL.test(url) || (allowLocalTunnel && /^http:\/\/127\.0\.0\.1:\d{2,5}$/.test(url))
    || (env("ALLOWED_TUNNEL_HOSTS") ?? "").split(",").map((h) => h.trim()).filter(Boolean).some((h) => url === `https://${h}`);

  const readState = async () => (await store.get(STATE_KEY)) ?? { status: "offline" };

  async function bridge(state, method, pathWithQuery, body, { timeout = BRIDGE_TIMEOUT_MS, range } = {}) {
    const raw = body === undefined ? "" : JSON.stringify(body);
    const headers = { ...sign(secret(), method, pathWithQuery, raw), "User-Agent": "ikers-netlify-api" };
    if (raw) headers["Content-Type"] = "application/json";
    if (range) headers.Range = range;
    return doFetch(state.url + pathWithQuery, { method, headers, body: raw || undefined, signal: AbortSignal.timeout(timeout), redirect: "error" });
  }

  const unreachable = (res) => res.status === 530 || res.status === 502 || res.status === 504 || (res.status >= 520 && res.status <= 530);

  // Los fallos se anotan solo si el PC sigue siendo el mismo registro: una petición que termina tarde
  // (justo cuando se hizo DETENER/INICIAR) no debe pisar el registro nuevo con datos del anterior.
  const sameRegistration = (a, b) => a.status === "online" && b.status === "online" && a.url === b.url && a.since === b.since;

  async function goOffline(reason) {
    await store.set(STATE_KEY, { status: "offline", reason, updatedAt: now() });
  }

  // Un fallo suelto del túnel gratuito (timeout, 502 un segundo) no apaga el servicio:
  // hace falta una racha de fallos seguidos. Los fallos se cuentan en el estado compartido.
  const MAX_FAILS = 4;
  async function noteFailure(state, reason) {
    const current = await readState();
    if (!sameRegistration(current, state)) return;
    const fails = (current.fails ?? 0) + 1;
    if (fails >= MAX_FAILS) await goOffline(`${reason} x${fails}`);
    else await store.set(STATE_KEY, { ...current, fails, lastFail: reason, updatedAt: now() });
  }
  async function noteSuccess(state) {
    if (!state.fails) return;
    const current = await readState();
    if (sameRegistration(current, state) && current.fails) await store.set(STATE_KEY, { ...current, fails: 0, updatedAt: now() });
  }

  // Las funciones de Netlify mueren a los 10 s: todo el reenvío (con su reintento) cabe en un presupuesto.
  const BUDGET_MS = 9000;

  /** Reenvía una petición al PC. Devuelve Response lista para el cliente.
   *  `tolerant`: para operaciones lentas por naturaleza (buscar): un timeout no cuenta como fallo del túnel. */
  async function forward(method, pathWithQuery, body, { stream = false, range, tolerant = false } = {}) {
    const state = await readState();
    if (state.status !== "online" || !state.url) return json(503, OFFLINE_BODY);
    let res;
    const attempts = method === "GET" && !tolerant ? 2 : 1; // un GET se puede repetir sin riesgo; un POST podría duplicar un trabajo
    const t0 = Date.now();
    let failure = "";
    let timedOut = false;
    for (let i = 0; i < attempts; i++) {
      const left = BUDGET_MS - (Date.now() - t0);
      if (i > 0 && left < 1500) break;
      failure = "";
      timedOut = false;
      const timeout = stream ? Math.min(25000, Math.max(left, 3000)) : i === 0 && attempts > 1 ? Math.min(BRIDGE_TIMEOUT_MS, 5500) : Math.min(BRIDGE_TIMEOUT_MS, left);
      try {
        res = await bridge(state, method, pathWithQuery, body, { timeout, range });
      } catch (e) {
        failure = "unreachable";
        timedOut = e?.name === "TimeoutError" || e?.name === "AbortError";
        continue;
      }
      if (unreachable(res)) failure = `tunnel ${res.status}`;
      if (!failure) break;
    }
    if (failure) {
      if (tolerant && timedOut) return json(504, { error: "El servidor tardó demasiado en responder. Inténtalo de nuevo." });
      await noteFailure(state, failure);
      return json(503, OFFLINE_BODY);
    }
    await noteSuccess(state);
    if (stream && res.ok) {
      const headers = { "Cache-Control": "no-store" };
      for (const h of ["content-type", "content-length", "content-disposition", "content-range", "accept-ranges"]) if (res.headers.get(h)) headers[h] = res.headers.get(h);
      return new Response(res.body, { status: res.status, headers }); // en streaming: el MP3 no se carga entero en memoria
    }
    const text = await res.text();
    let data;
    try { data = JSON.parse(text); } catch { data = { error: "Respuesta inesperada del servidor local" }; }
    return json(res.status, data);
  }

  async function readJson(req) {
    const text = await req.text();
    if (text.length > MAX_BODY) throw Object.assign(new Error("Cuerpo demasiado grande"), { code: 413 });
    try { return text ? JSON.parse(text) : {}; } catch { throw Object.assign(new Error("JSON no válido"), { code: 400 }); }
  }

  return async function handle(req) {
    const url = new URL(req.url);
    const path = url.pathname.replace(/\/+$/, "");
    const method = req.method.toUpperCase();
    try {
      // Registro del PC: no usa la clave de los clientes, sino la suya propia.
      if (path === "/api/server/register") {
        if (method !== "POST") return json(405, { error: "Método no permitido" });
        if (!registerAllowed(req)) return json(401, { error: "No autorizado" });
        const body = await readJson(req);
        if (body.status === "offline") {
          await store.set(STATE_KEY, { status: "offline", reason: "stopped", updatedAt: now() });
          return json(200, { status: "offline" });
        }
        if (body.status !== "online" || typeof body.url !== "string" || !tunnelOk(body.url)) {
          return json(400, { error: "Registro no válido" });
        }
        // Se comprueba que Netlify de verdad llega al PC antes de publicar ONLINE.
        let probe;
        try { probe = await bridge({ url: body.url }, "GET", "/bridge/health"); } catch { probe = null; }
        const info = probe && probe.ok ? await probe.json().catch(() => null) : null;
        if (!info?.ok) return json(502, { error: "Netlify no pudo llegar a tu PC a través del túnel" });
        const tools = body.tools && typeof body.tools === "object" ? Object.fromEntries(Object.entries(body.tools).slice(0, 8).map(([k, v]) => [String(k).slice(0, 20), String(v).slice(0, 20)])) : {};
        await store.set(STATE_KEY, { status: "online", url: body.url, tools, since: now(), updatedAt: now() });
        return json(200, { status: "online" });
      }

      if (!path.startsWith("/api/")) return json(404, { error: "No existe" });
      if (!authorized(req)) return json(401, { error: "API key missing or invalid" }, { "WWW-Authenticate": "Bearer" });

      if (path === "/api/health") {
        if (method !== "GET") return json(405, { error: "Método no permitido" });
        return json(200, { ok: true, service: "ikers-download-api", server: (await readState()).status });
      }

      if (path === "/api/server/status") {
        if (method !== "GET") return json(405, { error: "Método no permitido" });
        const state = await readState();
        if (state.status !== "online") return json(200, { ...OFFLINE_BODY, error: undefined, status: "offline" });
        const res = await forward("GET", "/bridge/health");
        if (res.status !== 200) return json(200, { status: "offline" });
        const live = await res.json();
        return json(200, { status: "online", url: state.url, since: state.since, tools: live.tools ?? state.tools, active: live.active ?? 0, pending: live.pending ?? 0 });
      }

      if (path === "/api/search/spotify") {
        if (method !== "GET") return json(405, { error: "Método no permitido" });
        const q = (url.searchParams.get("q") ?? "").trim();
        if (q.length < 1 || q.length > 100 || /[\u0000-\u001f]/.test(q)) return json(400, { error: "Escribe entre 1 y 100 caracteres" });
        return forward("GET", `/bridge/search?q=${encodeURIComponent(q)}`, undefined, { tolerant: true });
      }

      const engines = { "/api/download/spotify": "spotify", "/api/download/youtube-music": "youtube-music" };
      if (path in engines) {
        if (method !== "POST") return json(405, { error: "Método no permitido" });
        const body = await readJson(req);
        let engine, clean;
        try { [engine, clean] = detect(body.url); } catch (e) { return json(400, { error: e.message }); }
        if (engine !== engines[path]) return json(400, { error: "La dirección no corresponde a este servicio" });
        return forward("POST", "/bridge/jobs", { engine, url: clean });
      }

      const job = /^\/api\/jobs\/([a-f0-9]{16})(\/file)?$/.exec(path);
      if (job) {
        const id = job[1];
        if (job[2]) {
          if (method !== "GET") return json(405, { error: "Método no permitido" });
          const index = url.searchParams.get("index") ?? "0";
          if (!/^\d{1,5}$/.test(index)) return json(400, { error: "index no válido" });
          // Range (trozos de 1 MiB): el cliente reanuda tras un corte y ninguna petición dura de más.
          const range = req.headers.get("range");
          if (range && !/^bytes=\d{1,12}-\d{0,12}$/.test(range.trim())) return json(400, { error: "Range no válido" });
          return forward("GET", `/bridge/jobs/${id}/file?index=${index}`, undefined, { stream: true, range: range?.trim() });
        }
        if (method === "GET") return forward("GET", `/bridge/jobs/${id}`);
        if (method === "DELETE") return forward("DELETE", `/bridge/jobs/${id}`);
        return json(405, { error: "Método no permitido" });
      }
      return json(404, { error: "No existe" });
    } catch (e) {
      if (e?.code === 413 || e?.code === 400) return json(e.code, { error: e.message });
      return json(500, { error: "Error interno" });
    }
  };
}
