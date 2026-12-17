// Controlador del reproductor: la cola vive aquí; el motor (PC o Android) solo reproduce.
import * as Q from './queue.js';
import { Emitter } from './util.js';
import { dbGet, dbSet } from './db.js';

export class Player extends Emitter {
  constructor(engine, library, settings) {
    super();
    this.engine = engine;
    this.library = library;
    this.settings = settings;
    this.queue = Q.createQueue([]);
    this.state = { playing: false, position: 0, duration: 0, at: performance.now() };
    this.currentId = null;
    this.sleepUntil = 0;
    this.counted = null;
    this.errors = 0;
    engine.onState((s) => this.#onState(s));
    engine.onError?.((e) => this.#onError(e));
  }

  async init() {
    this.engine.setRepeat(this.settings.get('repeat'));
    this.engine.setVolume(this.settings.get('volume'));
    this.engine.setEq(this.settings.get('eqOn') ? this.settings.get('eq') : null);
    const saved = await dbGet('kv', 'session');
    const native = await this.engine.restore?.();
    if (native?.ids?.length) {
      // Android: la música seguía sonando con la app cerrada.
      const same = saved?.queue && saved.queue.list.join() === native.ids.join();
      this.queue = same ? { ...saved.queue, index: native.index } : Q.createQueue(native.ids, native.index);
      this.#onState(native);
    } else if (saved?.queue?.list.length) {
      const known = saved.queue.list.filter((id) => this.library.get(id));
      if (known.length) {
        const cur = saved.queue.list[saved.queue.index];
        const { queue } = Q.removeIds(saved.queue, new Set(saved.queue.list.filter((id) => !this.library.get(id))));
        this.queue = queue;
        const position = this.queue.list[this.queue.index] === cur ? saved.position || 0 : 0;
        await this.#load({ autoplay: false, position });
      }
    }
    this.emit('queue');
    setInterval(() => this.save(), 5000);
    window.addEventListener('pagehide', () => this.save());
  }

  save() {
    if (this.queue.list.length) dbSet('kv', 'session', { queue: this.queue, position: this.position() });
  }

  current() { return this.library.get(this.currentId) || null; }

  position() {
    const s = this.state;
    const extra = s.playing ? (performance.now() - s.at) / 1000 : 0;
    return Math.min(s.position + extra, s.duration || Infinity);
  }

  duration() { return this.state.duration || this.current()?.duration || 0; }

  #onState(s) {
    this.state = { ...s, at: performance.now() };
    if (s.index >= 0 && s.index < this.queue.list.length) this.queue.index = s.index;
    const id = this.queue.list[this.queue.index] ?? null;
    if (id !== this.currentId) {
      this.currentId = id;
      this.counted = null;
      this.emit('track', this.current());
      this.save();
    }
    if (s.playing) {
      this.errors = 0;
      if (this.counted !== id && s.position > 8) {
        this.counted = id;
        this.library.countPlay(id);
      }
    }
    this.emit('state', this.state);
  }

  #onError(message) {
    this.emit('error', message);
    if (++this.errors <= 3 && this.queue.list.length > 1) this.next();
  }

  #tracks() { return this.queue.list.map((id) => this.library.get(id)); }

  async #load(opts) {
    await this.engine.setQueue(this.#tracks(), this.queue.index, opts);
    this.#onState({ index: this.queue.index, playing: !!opts.autoplay, position: opts.position || 0, duration: this.library.get(this.queue.list[this.queue.index])?.duration || 0 });
  }

  /** Reproduce una lista empezando por `start`. */
  async playList(tracks, start = 0, { shuffle = this.settings.get('shuffle') } = {}) {
    if (!tracks.length) return;
    this.settings.set('shuffle', shuffle);
    const ids = tracks.map((t) => t.id);
    if (shuffle && start < 0) start = Math.floor(Math.random() * ids.length);
    this.queue = Q.createQueue(ids, Math.max(0, start), shuffle);
    await this.#load({ autoplay: true });
    this.emit('queue');
  }

  toggle() { if (this.currentId) this.state.playing ? this.engine.pause() : this.engine.play(); }
  pause() { this.engine.pause(); }
  seek(s) {
    this.state = { ...this.state, position: s, at: performance.now() };
    this.engine.seek(s);
    this.emit('state', this.state);
  }

  jump(index) {
    const n = this.queue.list.length;
    if (!n) return;
    this.engine.skipTo(((index % n) + n) % n);
  }
  next() { this.jump(this.queue.index + 1); }
  prev() { this.position() > 4 ? this.seek(0) : this.jump(this.queue.index - 1); }

  setShuffle(on) {
    this.settings.set('shuffle', on);
    this.#apply(Q.setShuffle(this.queue, on));
  }
  cycleRepeat() {
    const next = { off: 'all', all: 'one', one: 'off' }[this.settings.get('repeat')];
    this.settings.set('repeat', next);
    this.engine.setRepeat(next);
    return next;
  }

  #apply(queue) {
    const wasEmpty = !this.queue.list.length;
    this.queue = queue;
    if (!queue.list.length) return;
    if (wasEmpty) this.#load({ autoplay: true });
    else this.engine.updateQueue(this.#tracks(), queue.index);
    this.emit('queue');
  }

  playNext(tracks) { this.#apply(Q.playNext(this.queue, tracks.map((t) => t.id))); }
  addToQueue(tracks) { this.#apply(Q.append(this.queue, tracks.map((t) => t.id))); }
  removeFromQueue(pos) {
    if (pos === this.queue.index) return;
    this.#apply(Q.removeAt(this.queue, pos));
  }
  moveInQueue(from, to) { this.#apply(Q.move(this.queue, from, to)); }

  /** Al desconectar un USB se quitan sus canciones de la cola. */
  async dropTracks(gone) {
    const wasPlaying = this.state.playing;
    const { queue, currentGone } = Q.removeIds(this.queue, gone);
    if (queue.list.length === this.queue.list.length) return;
    this.queue = queue;
    if (!queue.list.length) {
      await this.engine.clear();
      this.currentId = null;
      this.state = { playing: false, position: 0, duration: 0, at: performance.now() };
      this.emit('track', null);
      this.emit('state', this.state);
    } else if (currentGone) {
      await this.#load({ autoplay: wasPlaying });
    } else {
      this.engine.updateQueue(this.#tracks(), queue.index);
    }
    this.emit('queue');
  }

  /** minutes = número, 'track' (al terminar la canción) o 0 para cancelar. */
  sleep(minutes) {
    this.sleepUntil = minutes === 'track' ? 'track' : minutes ? Date.now() + minutes * 60000 : 0;
    this.engine.setSleep(minutes === 'track' ? -1 : minutes ? minutes * 60000 : 0);
    this.emit('sleep', this.sleepUntil);
  }
}
