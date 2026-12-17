import { createPlatform } from './platform/index.js';
import { Settings } from './core/settings.js';
import { Library } from './core/library.js';
import { Player } from './core/player.js';
import { LyricsService } from './lyrics/service.js';
import { $, el, toast, installRipples, heartBurst, popLayer, layerDepth } from './ui/dom.js';
import { escapeHtml as esc } from './core/util.js';
import { icon } from './ui/icons.js';
import { createTheme } from './ui/theme.js';
import { createRouter } from './ui/views.js';
import { createNowPlaying } from './ui/nowplaying.js';
import { Updates } from './ui/updates.js';

async function boot() {
  const platform = createPlatform();
  const settings = new Settings();
  const library = new Library();
  const theme = createTheme(settings, platform);
  const lyrics = new LyricsService(platform, settings);
  const player = new Player(platform.engine, library, settings);
  const updates = new Updates(platform, settings);
  const ctx = { platform, settings, library, lyrics, player, updates, theme, scanning: false, viewSignal: undefined };
  library.dedupe = platform.name === 'android';
  await library.load();
  installRipples();

  ctx.toggleFavorite = (id, button) => {
    if (!id) return;
    const on = library.toggleFavorite(id);
    if (on && button && settings.get('animations')) heartBurst(button);
    for (const b of document.querySelectorAll(`.row[data-id="${CSS.escape(id)}"] .fav`)) {
      b.classList.toggle('heart', on);
      b.classList.toggle('on', on);
      b.innerHTML = icon(on ? 'heart' : 'heartO');
    }
    // La lista de favoritas cambia al quitar una; el resto solo actualiza el icono.
    if (['favorites'].includes(router.route.name)) router.refresh();
  };

  const router = createRouter(ctx);
  ctx.navigate = router.navigate;
  ctx.refresh = router.refresh;
  const now = createNowPlaying(ctx);
  ctx.openGroup = (kind, track) => {
    const group = library.group(kind).find((g) => g.tracks.some((t) => t.id === track.id));
    if (!group) return;
    if (!$('#now').hidden) { popLayer(); setTimeout(() => router.navigate({ name: kind, key: group.key }), 60); }
    else router.navigate({ name: kind, key: group.key });
  };

  // ---- Fuentes de música (carpetas, USB, dispositivo) ----
  const scans = new Map();
  ctx.scanSource = async (source) => {
    if (scans.has(source.id)) return scans.get(source.id);
    if (source.needsAccess) return ctx.addSource({ volumeId: source.volumeId });
    const job = (async () => {
      ctx.scanning = true;
      const banner = el(`<div class="banner"><span>Buscando música en <b>${esc(source.name)}</b>… <small></small><div class="progress-line"><i style="width:0"></i></div></span></div>`);
      const slow = setTimeout(() => $('#banners').append(banner), 500);
      try {
        const tracks = await platform.scan(source, library.cachedFor(source.id), (p) => {
          banner.querySelector('small').textContent = `${p.done}/${p.total}`;
          banner.querySelector('i').style.width = `${p.total ? (p.done / p.total) * 100 : 0}%`;
        });
        const had = new Set(library.cachedFor(source.id).map((t) => t.id));
        const ids = new Set(tracks.map((t) => t.id));
        library.setSourceTracks(source.id, tracks);
        const gone = new Set([...had].filter((id) => !ids.has(id)));
        if (gone.size) await player.dropTracks(gone);
      } catch (e) {
        console.error(e);
        toast(`No se pudo leer ${source.name}`);
      } finally {
        clearTimeout(slow);
        banner.remove();
        scans.delete(source.id);
        ctx.scanning = scans.size > 0;
        router.refresh();
        now.repaint();
      }
    })();
    scans.set(source.id, job);
    return job;
  };

  const known = new Map();
  ctx.refreshSources = async ({ announce = false } = {}) => {
    const sources = await platform.getSources();
    library.sources = sources;
    const ids = new Set(sources.filter((s) => s.available !== false && !s.needsAccess).map((s) => s.id));
    // Fuentes que ya no están (USB desconectado)
    for (const id of [...library.bySource.keys()]) {
      if (!ids.has(id)) await player.dropTracks(library.dropSource(id));
    }
    for (const [id, name] of known) if (!sources.some((s) => s.id === id)) { toast(`${name} desconectado`); known.delete(id); }
    router.refresh();
    for (const s of sources) {
      const isNew = !known.has(s.id);
      known.set(s.id, s.name);
      if (isNew && announce && s.kind === 'usb') usbBanner(s);
      if (ids.has(s.id) && (isNew || !announce)) ctx.scanSource(s);
    }
  };

  function usbBanner(s) {
    const b = el(`<div class="banner"><span><b>USB detectado:</b> ${esc(s.name)}</span><button class="btn primary">${s.needsAccess ? 'Permitir acceso' : 'Ver música'}</button><button class="btn">Cerrar</button></div>`);
    const [go, no] = b.querySelectorAll('button');
    go.onclick = () => { b.remove(); ctx.openSource(s); };
    no.onclick = () => b.remove();
    $('#banners').append(b);
    setTimeout(() => b.remove(), 20000);
  }

  ctx.openSource = async (s) => {
    if (s.needsAccess) return ctx.addSource({ volumeId: s.volumeId });
    router.navigate({ name: 'source', key: s.id });
    await ctx.scanSource(s);
  };

  ctx.addSource = async (opts) => {
    try {
      const source = await platform.addSource(opts);
      if (!source) return;
      known.delete(source.id);
      await ctx.refreshSources();
      toast(`Añadido: ${source.name}`);
    } catch (e) {
      console.error(e);
      toast('No se pudo añadir');
    }
  };

  ctx.removeSource = async (s) => {
    await platform.removeSource(s.id);
    known.delete(s.id);
    await ctx.refreshSources();
  };

  library.on('change', () => { router.refresh(); });

  player.on('track', (t) => {
    document.querySelectorAll('.row.current').forEach((r) => r.classList.remove('current'));
    if (!t) { document.title = "Iker's Music Player"; return; }
    document.querySelectorAll(`.row[data-id="${CSS.escape(t.id)}"]`).forEach((r) => r.classList.add('current'));
    document.title = `${t.title} · ${t.artist}`;
    platform.artwork(t).then((url) => { if (player.currentId === t.id) theme.fromArt(url); });
    // Letra en segundo plano: la actual y la siguiente, para que aparezcan al instante.
    lyrics.get(t).then(() => {
      const next = library.get(player.queue.list[player.queue.index + 1]);
      if (next) lyrics.get(next);
    }).catch((e) => console.warn(e));
  });
  player.on('error', (m) => toast(m));

  // ---- Teclado y arrastrar/soltar (PC) ----
  document.addEventListener('keydown', (e) => {
    if (e.target.closest('input, textarea')) { if (e.key === 'Escape') e.target.blur(); return; }
    const k = e.key;
    if (k === ' ' && !e.target.closest('button')) { e.preventDefault(); player.toggle(); }
    else if (k === 'ArrowRight') e.ctrlKey ? player.next() : player.seek(player.position() + 5);
    else if (k === 'ArrowLeft') e.ctrlKey ? player.prev() : player.seek(Math.max(0, player.position() - 5));
    else if (k === 'ArrowUp' || k === 'ArrowDown') { e.preventDefault(); now.setVolume(settings.get('volume') + (k === 'ArrowUp' ? 0.05 : -0.05)); }
    else if (k.toLowerCase() === 'l') now.toggleLyrics();
    else if (k.toLowerCase() === 'f') { e.preventDefault(); $('#top input').focus(); }
    else if (k === 'Escape' && layerDepth()) popLayer();
  });
  if (platform.addPaths) {
    document.addEventListener('dragover', (e) => { if (e.dataTransfer.types.includes('Files')) e.preventDefault(); });
    document.addEventListener('drop', async (e) => {
      if (!e.dataTransfer.files.length) return;
      e.preventDefault();
      const r = await platform.addPaths(e.dataTransfer.files);
      if (r?.added) await ctx.refreshSources();
      if (r?.tracks?.length) openFiles(r.tracks);
    });
  }
  function openFiles(tracks) {
    library.setSourceTracks('opened', tracks);
    player.playList(library.ofIds(tracks.map((t) => t.id)), 0, { shuffle: false });
  }

  router.render();
  await platform.init?.().catch((e) => console.warn(e));
  // La fuente «opened» (archivos sueltos) es temporal.
  if (library.bySource.has('opened')) library.dropSource('opened');
  const firstSources = await platform.getSources().catch(() => []);
  library.sources = firstSources;
  await player.init().catch((e) => console.warn(e));
  await ctx.refreshSources().catch((e) => { console.error(e); toast('No se pudo cargar la biblioteca'); });
  platform.onSources(() => ctx.refreshSources({ announce: true }));
  platform.onOpenFiles?.(openFiles);
  updates.init().catch((e) => console.warn(e));
  window.ikm = ctx; // útil para depurar
}

boot().catch((e) => {
  console.error(e);
  document.body.append(Object.assign(document.createElement('pre'), { textContent: `Error al iniciar: ${e.message}`, style: 'position:fixed;inset:auto 0 0 0;padding:20px;z-index:99;background:#300;color:#fff' }));
});
