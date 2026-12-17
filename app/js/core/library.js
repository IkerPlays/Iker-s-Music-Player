// Biblioteca en memoria + caché, favoritas, listas y estadísticas.
import { dbGet, dbSet } from './db.js';
import { Emitter, norm, debounce } from './util.js';

export const SORTS = {
  title: ['Nombre', (a, b) => a.title.localeCompare(b.title, 'es', { numeric: true })],
  artist: ['Artista', (a, b) => a.artist.localeCompare(b.artist, 'es') || SORTS.album[1](a, b)],
  album: ['Álbum', (a, b) => a.album.localeCompare(b.album, 'es') || (a.trackNo || 0) - (b.trackNo || 0) || a.title.localeCompare(b.title, 'es')],
  added: ['Más recientes', (a, b) => (b.mtime || 0) - (a.mtime || 0)],
  duration: ['Duración', (a, b) => a.duration - b.duration],
};

export function tidy(t) {
  return {
    ...t,
    title: (t.title || '').trim() || 'Sin título',
    artist: (t.artist && t.artist !== '<unknown>' ? t.artist.trim() : '') || 'Artista desconocido',
    album: (t.album || '').trim() || 'Álbum desconocido',
    duration: t.duration || 0,
  };
}

export class Library extends Emitter {
  constructor() {
    super();
    this.bySource = new Map(); // sourceId -> Track[]
    this.sources = [];
    this.tracks = new Map(); // id -> Track
    this.favorites = new Set();
    this.playlists = [];
    this.stats = {}; // id -> {plays, last}
    this.persist = debounce(() => this.#persist(), 400);
  }

  async load() {
    this.favorites = new Set((await dbGet('kv', 'favorites')) || []);
    this.playlists = (await dbGet('kv', 'playlists')) || [];
    this.stats = (await dbGet('kv', 'stats')) || {};
    const cached = (await dbGet('tracks', 'all')) || {};
    for (const [id, list] of Object.entries(cached)) this.bySource.set(id, list);
    this.#rebuild();
  }

  #persist() {
    dbSet('kv', 'favorites', [...this.favorites]);
    dbSet('kv', 'playlists', this.playlists);
    dbSet('kv', 'stats', this.stats);
  }

  #rebuild() {
    this.tracks.clear();
    const seen = new Set();
    for (const list of this.bySource.values()) {
      for (const t of list) {
        // En Android la misma canción puede llegar por el sistema y por una carpeta añadida.
        const copy = this.dedupe && t.size ? `${t.size}|${norm(t.title)}` : null;
        if (copy && seen.has(copy)) continue;
        if (copy) seen.add(copy);
        this.tracks.set(t.id, t);
      }
    }
    this.emit('change');
  }

  saveCache = debounce(() => dbSet('tracks', 'all', Object.fromEntries(this.bySource)), 500);

  cachedFor(sourceId) { return this.bySource.get(sourceId) || []; }

  setSourceTracks(sourceId, tracks) {
    this.bySource.set(sourceId, tracks.map((t) => tidy({ ...t, sourceId })));
    this.saveCache();
    this.#rebuild();
  }

  dropSource(sourceId) {
    const gone = new Set(this.cachedFor(sourceId).map((t) => t.id));
    this.bySource.delete(sourceId);
    this.saveCache();
    this.#rebuild();
    return gone;
  }

  get(id) { return this.tracks.get(id); }
  all(sort = 'title') { return [...this.tracks.values()].sort((SORTS[sort] || SORTS.title)[1]); }
  ofIds(ids) { return ids.map((id) => this.tracks.get(id)).filter(Boolean); }

  group(by) {
    const map = new Map();
    for (const t of this.tracks.values()) {
      const key = by === 'album' ? `${norm(t.album)}|${norm(t.albumArtist || (t.album === 'Álbum desconocido' ? '' : t.folder || t.artist))}`
        : by === 'artist' ? norm(t.artist) : t.folder || '';
      if (!map.has(key)) {
        map.set(key, {
          key,
          name: by === 'album' ? t.album : by === 'artist' ? t.artist : (t.folder || '').split(/[\\/]/).filter(Boolean).pop() || 'Raíz',
          sub: by === 'album' ? t.albumArtist || t.artist : by === 'folder' ? t.folder : '',
          tracks: [],
        });
      }
      map.get(key).tracks.push(t);
    }
    for (const g of map.values()) {
      g.tracks.sort(SORTS.album[1]);
      if (by === 'album' && g.tracks.some((t) => t.artist !== g.tracks[0].artist) && !g.tracks[0].albumArtist) g.sub = 'Varios artistas';
    }
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name, 'es', { numeric: true }));
  }

  search(q) {
    const words = norm(q).split(/\s+/).filter(Boolean);
    if (!words.length) return [];
    return this.all().filter((t) => {
      const hay = norm(`${t.title} ${t.artist} ${t.album} ${t.folder || ''}`);
      return words.every((w) => hay.includes(w));
    });
  }

  toggleFavorite(id) {
    if (!this.favorites.delete(id)) this.favorites.add(id);
    this.persist();
    this.emit('favorites', id);
    return this.favorites.has(id);
  }

  countPlay(id) {
    const s = (this.stats[id] ||= { plays: 0, last: 0 });
    s.plays++;
    s.last = Date.now();
    this.persist();
  }

  recent() { return this.#byStat('last'); }
  mostPlayed() { return this.#byStat('plays'); }
  #byStat(field) {
    return Object.entries(this.stats).sort((a, b) => b[1][field] - a[1][field]).map(([id]) => this.tracks.get(id)).filter(Boolean).slice(0, 100);
  }

  createPlaylist(name, ids = []) {
    const p = { id: `pl-${Date.now().toString(36)}`, name, tracks: [...ids] };
    this.playlists.push(p);
    this.persist();
    this.emit('change');
    return p;
  }
  updatePlaylist(id, patch) {
    Object.assign(this.playlists.find((p) => p.id === id) || {}, patch);
    this.persist();
    this.emit('change');
  }
  deletePlaylist(id) {
    this.playlists = this.playlists.filter((p) => p.id !== id);
    this.persist();
    this.emit('change');
  }
}
