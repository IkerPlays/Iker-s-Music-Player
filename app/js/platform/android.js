// Android: todo lo nativo está en android/app/src/main/java/.
export function createAndroidPlatform(Cap) {
  const { MusicLibrary: lib, MusicPlayer: player, Updater: up } = Cap.Plugins;
  const src = (path) => (path ? Cap.convertFileSrc(path) : null);

  let onState = () => {}, onError = () => {};
  player.addListener('state', (s) => onState(s));
  player.addListener('error', (e) => onError(e.message));

  const item = (t) => ({ id: t.id, uri: t.uri, title: t.title, artist: t.artist, album: t.album, art: t.artPath || '' });

  const engine = {
    onState: (f) => { onState = f; },
    onError: (f) => { onError = f; },
    setQueue: (list, index, { position = 0, autoplay = true } = {}) => player.setQueue({ items: list.map(item), index, position, autoplay }),
    updateQueue: (list, index) => player.updateQueue({ items: list.map(item), index }),
    restore: () => player.getQueue(),
    clear: () => player.clear(),
    play: () => player.play(),
    pause: () => player.pause(),
    seek: (s) => player.seek({ position: s }),
    skipTo: (index) => player.skipTo({ index }),
    setRepeat: (mode) => player.setRepeat({ mode }),
    setVolume: () => {}, // en Android se usan los botones de volumen
    setEq: (gains) => player.setEq({ enabled: !!gains, gains: gains || [0, 0, 0, 0, 0] }),
    setSleep: (ms) => player.setSleep({ ms }),
    analyser: () => null,
  };
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) player.getQueue().then((s) => s?.ids?.length && onState(s));
  });

  // Carátulas bajo demanda, de dos en dos para no atascar el móvil.
  const artCache = new Map(), waiting = [];
  let busy = 0;
  const pump = () => {
    while (busy < 2 && waiting.length) {
      const { t, done } = waiting.pop();
      busy++;
      lib.getArtwork({ uri: t.uri }).then((r) => { t.artPath = r.path || ''; done(src(r.path)); })
        .catch(() => done(null)).finally(() => { busy--; pump(); });
    }
  };

  return {
    name: 'android',
    engine,
    async init() { await lib.ensurePermissions(); },
    getSources: async () => (await lib.getSources()).sources,
    addSource: async (opts) => (await lib.pickFolder({ volumeId: opts?.volumeId || '' })).source || null,
    removeSource: (id) => lib.removeSource({ id }),
    async scan(source, cached, onProgress) {
      const handle = await lib.addListener('scanProgress', (p) => p.sourceId === source.id && onProgress?.(p));
      try {
        const { tracks } = await lib.scan({ id: source.id, known: cached.map((t) => ({ id: t.id, mtime: t.mtime, size: t.size, title: t.title, artist: t.artist, album: t.album, albumArtist: t.albumArtist || '', duration: t.duration, trackNo: t.trackNo || 0 })) });
        const old = new Map(cached.map((t) => [t.id, t]));
        return tracks.map((t) => {
          const prev = old.get(t.id);
          return prev && prev.mtime === t.mtime ? { ...t, art: prev.art, artPath: prev.artPath } : t;
        });
      } finally { handle.remove(); }
    },
    onSources: (fn) => lib.addListener('volumesChanged', fn),
    artwork(t) {
      if (t.art !== undefined) return Promise.resolve(t.art);
      t.artPromise ||= new Promise((done) => { waiting.push({ t, done: (url) => { t.art = url; delete t.artPromise; done(url); } }); pump(); });
      return t.artPromise;
    },
    readLyrics: async (t) => (await lib.readLyrics({ uri: t.uri, lrcUri: t.lrcUri || '' })).text || null,
    updater: {
      version: async () => (await up.getVersion()).version,
      // La comprobación la hace app/js/ui/updates.js contra GitHub Releases.
      download: (url, size) => up.downloadAndInstall({ url, size }),
      onProgress: (fn) => up.addListener('progress', fn),
    },
  };
}
