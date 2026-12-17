// Obtiene letras en segundo plano: caché → .lrc / etiquetas del archivo → LRCLIB.
import { dbGet, dbSet, dbDel, dbClear } from '../core/db.js';
import { Emitter, norm } from '../core/util.js';
import { findLyrics, guessMeta } from './provider.js';
import { isSynced } from './lrc.js';

const RETRY_MISS_MS = 3 * 24 * 3600 * 1000;

export const lyricsKey = (t) => {
  const m = guessMeta(t);
  return `${norm(m.artist)}|${norm(m.title)}|${Math.round(m.duration / 3)}`;
};

export class LyricsService extends Emitter {
  constructor(platform, settings) {
    super();
    this.platform = platform;
    this.settings = settings;
    this.pending = new Map();
    this.bulk = null;
  }

  async get(track, { force = false } = {}) {
    const key = lyricsKey(track);
    if (!force && this.pending.has(key)) return this.pending.get(key);
    const job = this.#resolve(track, key, force).finally(() => this.pending.delete(key));
    this.pending.set(key, job);
    return job;
  }

  async #resolve(track, key, force) {
    const cached = await dbGet('lyrics', key);
    if (cached && !force) {
      if (!cached.miss || Date.now() - cached.at < RETRY_MISS_MS) return cached;
    }
    let local = null;
    try {
      const text = await this.platform.readLyrics(track);
      if (text?.trim()) {
        local = { synced: isSynced(text) ? text : null, plain: isSynced(text) ? null : text, source: 'Archivo', offset: 0 };
      }
    } catch (e) { console.warn('letra local', e); }
    if (local?.synced) return this.#save(key, local);
    if (!this.settings.get('onlineLyrics')) return local || cached || { miss: true, disabled: true };
    try {
      const online = await findLyrics(track);
      if (online?.synced || online?.instrumental) return this.#save(key, { ...online, offset: 0 });
      if (local) return this.#save(key, local);
      if (online) return this.#save(key, { ...online, offset: 0 });
      return this.#save(key, { miss: true });
    } catch (e) {
      // Sin conexión: no se guarda el fallo, se reintentará.
      return local || cached || { miss: true, offline: true };
    }
  }

  async #save(key, value) {
    const entry = { ...value, at: Date.now() };
    await dbSet('lyrics', key, entry);
    this.emit('saved', { key, entry });
    return entry;
  }

  set(track, value) { return this.#save(lyricsKey(track), value); }
  remove(track) { return dbDel('lyrics', lyricsKey(track)); }
  clear() { return dbClear('lyrics'); }

  /** Descarga las letras de muchas canciones, poco a poco y sin molestar. */
  async downloadAll(tracks, onProgress) {
    if (this.bulk) return;
    const job = (this.bulk = { cancel: false });
    let done = 0, found = 0, offline = 0;
    for (const t of tracks) {
      if (job.cancel) break;
      const before = await dbGet('lyrics', lyricsKey(t));
      const r = await this.get(t);
      if (r && !r.miss) found++;
      offline = r?.offline ? offline + 1 : 0;
      onProgress?.({ done: ++done, total: tracks.length, found });
      if (offline >= 3) break;
      if (!before) await new Promise((res) => setTimeout(res, 350));
    }
    this.bulk = null;
    return { done, found, total: tracks.length };
  }

  cancelBulk() { if (this.bulk) this.bulk.cancel = true; }
}
