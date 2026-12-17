// Búsqueda de letras en LRCLIB (https://lrclib.net): gratis y sin clave.
import { norm } from '../core/util.js';

const API = 'https://lrclib.net/api';
const HEADERS = { 'Lrclib-Client': "Iker's Music Player (https://github.com/IkerPlays/Iker-s-Music-Player)" };

const JUNK = /\s*[([{][^)\]}]*\b(official|oficial|video|vídeo|audio|lyrics?|letra|visuali[sz]er|remaster(ed|izado)?|hd|4k|mv|prod\.?|topic)\b[^)\]}]*[)\]}]/gi;

export function cleanTitle(title) {
  return String(title || '')
    .replace(/\.(mp3|m4a|flac|wav|ogg|opus|aac)$/i, '')
    .replace(JUNK, '')
    .replace(/_/g, ' ')
    .replace(/^\s*\d{1,3}\s*[.\-)]\s+/, '')
    .replace(/\s+/g, ' ')
    .trim();
}

export const unknownArtist = (a) => !a || /^(<unknown>|unknown( artist)?|artista desconocido|desconocido|various artists|varios( artistas)?)$/i.test(a.trim());

/** Deduce artista y título aunque el archivo no tenga etiquetas ("Artista - Título.mp3"). */
export function guessMeta(track) {
  let title = cleanTitle(track.title);
  let artist = unknownArtist(track.artist) ? '' : track.artist.trim();
  const parts = title.split(/\s+[-–—]\s+/);
  if (parts.length >= 2) {
    if (!artist) { artist = parts[0]; title = parts.slice(1).join(' - '); }
    else if (norm(parts[0]) === norm(artist)) title = parts.slice(1).join(' - ');
  }
  artist = artist.replace(/\s*[-–]\s*topic$/i, '').split(/\s*(?:;|\/|,| feat\.? | ft\.? )\s*/i)[0];
  return { title, artist, album: track.album || '', duration: Math.round(track.duration || 0) };
}

const bare = (s) => norm(cleanTitle(s)).replace(/\s*[([].*?[)\]]/g, '').replace(/\s+(feat|ft)\.? .*$/, '').replace(/[^\p{L}\p{N}]+/gu, ' ').trim();

function similarity(a, b) {
  a = bare(a); b = bare(b);
  if (!a || !b) return 0;
  if (a === b) return 1;
  if (a.includes(b) || b.includes(a)) return 0.7;
  const A = new Set(a.split(' ')), B = new Set(b.split(' '));
  let common = 0;
  for (const w of A) if (B.has(w)) common++;
  return common / Math.max(A.size, B.size);
}

/** Puntúa un resultado; -1 = descartado (no es la misma canción). */
export function score(meta, r) {
  const title = similarity(meta.title, r.trackName);
  if (title < 0.6) return -1;
  const artist = meta.artist ? similarity(meta.artist, r.artistName) : 0.5;
  if (meta.artist && artist < 0.4) return -1;
  const diff = meta.duration && r.duration ? Math.abs(meta.duration - r.duration) : null;
  // Sin artista solo aceptamos si la duración coincide casi exacta.
  if (!meta.artist && (diff === null || diff > 3)) return -1;
  let s = title * 4 + artist * 3;
  if (diff !== null) s += diff <= 2 ? 3 : diff <= 5 ? 1.5 : diff <= 12 ? 0 : -3;
  if (r.syncedLyrics) s += diff === null || diff <= 8 ? 2.5 : 0;
  return s;
}

function toResult(r, durationOk = true) {
  if (!r) return null;
  if (r.instrumental) return { instrumental: true, synced: null, plain: null, source: 'LRCLIB' };
  const synced = durationOk ? r.syncedLyrics : null; // otra versión: no desincronizar
  const plain = r.plainLyrics || (r.syncedLyrics ? r.syncedLyrics.replace(/^\[.*?\]\s?/gm, '') : null);
  if (!synced && !plain) return null;
  return { synced: synced || null, plain, source: 'LRCLIB' };
}

async function getJson(url, fetchFn) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 15000);
  try {
    const res = await fetchFn(url, { headers: HEADERS, signal: ctrl.signal });
    if (res.status === 404) return null;
    if (!res.ok) throw new Error(`LRCLIB ${res.status}`);
    return await res.json();
  } finally {
    clearTimeout(timer);
  }
}

export async function searchLyrics(query, fetchFn = fetch) {
  return (await getJson(`${API}/search?${new URLSearchParams({ q: query })}`, fetchFn)) || [];
}

/** Devuelve {synced, plain, source} | {instrumental} | null. Lanza si no hay conexión. */
export async function findLyrics(track, fetchFn = fetch) {
  const meta = guessMeta(track);
  if (!meta.title) return null;
  let fallback = null;

  if (meta.artist && meta.duration) {
    const params = new URLSearchParams({ track_name: meta.title, artist_name: meta.artist, duration: meta.duration });
    if (meta.album) params.set('album_name', meta.album);
    const exact = await getJson(`${API}/get?${params}`, fetchFn);
    if (exact?.syncedLyrics || exact?.instrumental) return toResult(exact);
    fallback = toResult(exact);
  }

  const queries = [];
  if (meta.artist) queries.push({ track_name: meta.title, artist_name: meta.artist });
  queries.push({ q: `${meta.artist} ${meta.title}`.trim() });
  for (const q of queries) {
    const list = (await getJson(`${API}/search?${new URLSearchParams(q)}`, fetchFn)) || [];
    const ranked = list.map((r) => [score(meta, r), r]).filter(([s]) => s >= 0).sort((a, b) => b[0] - a[0]);
    if (!ranked.length) continue;
    const best = ranked[0][1];
    const ok = !meta.duration || !best.duration || Math.abs(meta.duration - best.duration) <= 8;
    const result = toResult(best, ok);
    if (result?.synced || result?.instrumental) return result;
    fallback ||= result;
  }
  return fallback;
}
