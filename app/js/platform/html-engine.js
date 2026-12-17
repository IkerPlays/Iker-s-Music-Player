// Motor de audio para PC (y navegador): <audio> + Web Audio (ecualizador y visualizador).
export const EQ_BANDS = [60, 230, 910, 3600, 14000];

export function createHtmlEngine() {
  const audio = new Audio();
  audio.preload = 'auto';
  let tracks = [], index = -1, repeat = 'off', ctx, analyser, filters = [], eq = null;
  let onState = () => {}, onError = () => {}, sleepTimer = 0, sleepAtEnd = false, loadId = 0;

  const emit = () => onState({ index, playing: !audio.paused && !audio.ended, position: audio.currentTime || 0, duration: Number.isFinite(audio.duration) ? audio.duration : tracks[index]?.duration || 0 });

  function graph() {
    if (ctx) return;
    try {
      ctx = new AudioContext();
      const src = ctx.createMediaElementSource(audio);
      filters = EQ_BANDS.map((f, i) => {
        const n = ctx.createBiquadFilter();
        n.type = i === 0 ? 'lowshelf' : i === EQ_BANDS.length - 1 ? 'highshelf' : 'peaking';
        n.frequency.value = f;
        n.Q.value = 1;
        return n;
      });
      analyser = ctx.createAnalyser();
      analyser.fftSize = 256;
      analyser.smoothingTimeConstant = 0.8;
      [src, ...filters, analyser, ctx.destination].reduce((a, b) => (a.connect(b), b));
      applyEq();
    } catch (e) { console.warn('Web Audio no disponible', e); ctx = null; }
  }
  const applyEq = () => filters.forEach((f, i) => { f.gain.value = eq?.[i] || 0; });

  async function play() {
    graph();
    if (ctx?.state === 'suspended') await ctx.resume();
    try { await audio.play(); } catch (e) { if (e.name !== 'AbortError') console.warn(e); }
  }

  function load(i, position = 0, autoplay = true) {
    index = i;
    const t = tracks[i];
    if (!t) return;
    const id = ++loadId;
    audio.src = t.url;
    if (position) audio.addEventListener('loadedmetadata', () => { if (id === loadId) audio.currentTime = position; }, { once: true });
    mediaSession(t);
    if (autoplay) play();
    emit();
  }

  let artBlob = '';
  async function mediaSession(t) {
    if (!('mediaSession' in navigator)) return;
    const meta = { title: t.title, artist: t.artist, album: t.album };
    navigator.mediaSession.metadata = new MediaMetadata(meta);
    if (!t.art) return;
    try {
      // Los controles del sistema solo aceptan http, data o blob.
      const blob = await (await fetch(t.art)).blob();
      if (tracks[index]?.id !== t.id) return;
      URL.revokeObjectURL(artBlob);
      artBlob = URL.createObjectURL(blob);
      navigator.mediaSession.metadata = new MediaMetadata({ ...meta, artwork: [{ src: artBlob, type: blob.type }] });
    } catch { /* sin carátula */ }
  }

  const skip = (d) => tracks.length && load((index + d + tracks.length) % tracks.length);
  if ('mediaSession' in navigator) {
    const ms = navigator.mediaSession;
    ms.setActionHandler('play', play);
    ms.setActionHandler('pause', () => audio.pause());
    ms.setActionHandler('previoustrack', () => (audio.currentTime > 4 ? (audio.currentTime = 0) : skip(-1)));
    ms.setActionHandler('nexttrack', () => skip(1));
    ms.setActionHandler('seekto', (d) => { audio.currentTime = d.seekTime; });
  }

  audio.addEventListener('ended', () => {
    if (sleepAtEnd) { sleepAtEnd = false; emit(); return; }
    if (repeat === 'one') { audio.currentTime = 0; play(); }
    else if (index < tracks.length - 1) load(index + 1);
    else if (repeat === 'all') load(0);
    else emit();
  });
  for (const ev of ['play', 'pause', 'durationchange', 'seeked', 'playing']) audio.addEventListener(ev, emit);
  audio.addEventListener('error', () => { if (audio.getAttribute('src')) onError(`No se pudo reproducir «${tracks[index]?.title || ''}»`); });
  setInterval(() => { if (!audio.paused) emit(); }, 500);

  return {
    onState: (f) => { onState = f; },
    onError: (f) => { onError = f; },
    async setQueue(list, i, { position = 0, autoplay = true } = {}) { tracks = list; load(i, position, autoplay); },
    updateQueue(list, i) { tracks = list; index = i; },
    async clear() { tracks = []; index = -1; audio.pause(); audio.removeAttribute('src'); audio.load(); },
    play,
    pause: () => audio.pause(),
    seek: (s) => { audio.currentTime = s; },
    skipTo: (i) => load(i),
    setRepeat: (r) => { repeat = r; },
    setVolume: (v) => { audio.volume = v; },
    setEq: (g) => { eq = g; applyEq(); },
    setSleep(ms) {
      clearTimeout(sleepTimer);
      sleepAtEnd = ms === -1;
      if (ms > 0) sleepTimer = setTimeout(() => audio.pause(), ms);
    },
    analyser: () => analyser || null,
  };
}
