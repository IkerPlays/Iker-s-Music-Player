import { Emitter } from './util.js';

const DEFAULTS = {
  theme: 'dark', accent: 'auto', onlineLyrics: true, visualizer: true, animations: true,
  eqOn: false, eq: [0, 0, 0, 0, 0], volume: 1, repeat: 'off', shuffle: false,
  sort: 'title', tab: 'songs', lyricsSize: 'm', autoUpdate: true,
};

export class Settings extends Emitter {
  constructor() {
    super();
    let saved = {};
    try { saved = JSON.parse(localStorage.getItem('ikm-settings') || '{}'); } catch { /* sin ajustes */ }
    this.data = { ...DEFAULTS, ...saved };
  }
  get(k) { return this.data[k]; }
  set(k, v) {
    this.data[k] = v;
    try { localStorage.setItem('ikm-settings', JSON.stringify(this.data)); } catch { /* lleno */ }
    this.emit(k, v);
    this.emit('change', k);
  }
}
