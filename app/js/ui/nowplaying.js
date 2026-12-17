// Mini reproductor y pantalla «Reproduciendo» (carátula, letra, cola, gestos).
import { $, el, artEl, pushLayer, popLayer, menu } from './dom.js';
import { icon } from './icons.js';
import { escapeHtml as esc, fmtTime, clamp, hashHue } from '../core/util.js';
import { createVisualizer } from './visualizer.js';
import { createLyricsView } from './lyricsview.js';
import { sleepMenu } from './settings.js';
import { trackMenu } from './tracklist.js';

const controlsHtml = () => `<div class="controls">
  <button class="icon-btn shuffle-btn" aria-label="Aleatorio">${icon('shuffle')}</button>
  <button class="icon-btn skip prev-btn" aria-label="Anterior">${icon('prev')}</button>
  <button class="play-btn" aria-label="Reproducir o pausar">${icon('play')}</button>
  <button class="icon-btn skip next-btn" aria-label="Siguiente">${icon('next')}</button>
  <button class="icon-btn repeat-btn" aria-label="Repetir">${icon('repeat')}</button></div>`;
const timelineHtml = () => `<div class="timeline"><span class="cur">0:00</span><input type="range" class="seek" min="0" max="1000" value="0" aria-label="Posición"><span class="dur">0:00</span></div>`;

export function createNowPlaying(ctx) {
  const { player, library, settings, platform, theme } = ctx;
  const mini = $('#mini'), now = $('#now');
  let open = false, view = null, panelMode = 'lyrics', showPanel = false, lastIndex = 0, raf = 0, playingShown = null;

  mini.innerHTML = `<button class="mini-info" aria-label="Abrir reproductor"><div></div><div><b></b><small></small></div></button>
    <div class="mini-center">${controlsHtml()}${timelineHtml()}</div>
    <div class="mini-right"><button class="icon-btn lyr" aria-label="Letra">${icon('lyrics')}</button><button class="icon-btn que" aria-label="Cola">${icon('queue')}</button>${platform.name === 'android' ? '' : `${icon('volume')}<input type="range" class="seek vol" min="0" max="100" aria-label="Volumen">`}</div>
    <div class="thin"><i></i></div>`;

  function bindControls(root) {
    $('.play-btn', root).onclick = () => player.toggle();
    $('.next-btn', root).onclick = () => player.next();
    $('.prev-btn', root).onclick = () => player.prev();
    $('.shuffle-btn', root).onclick = () => { player.setShuffle(!settings.get('shuffle')); sync(); };
    $('.repeat-btn', root).onclick = () => { player.cycleRepeat(); sync(); };
    const seek = $('.timeline .seek', root);
    seek.addEventListener('input', () => { seek.dataset.drag = '1'; const t = (seek.value / 1000) * player.duration(); $('.cur', root).textContent = fmtTime(t); seek.style.setProperty('--p', `${seek.value / 10}%`); });
    seek.addEventListener('change', () => { delete seek.dataset.drag; player.seek((seek.value / 1000) * player.duration()); });
  }
  bindControls(mini);
  $('.mini-info', mini).onclick = () => show(false);
  $('.lyr', mini).onclick = () => show(true, 'lyrics');
  $('.que', mini).onclick = () => show(true, 'queue');
  const vol = $('.vol', mini);
  const setVolume = (v) => {
    v = clamp(v, 0, 1);
    settings.set('volume', v);
    player.engine.setVolume(v);
    if (vol) { vol.value = v * 100; vol.style.setProperty('--p', `${v * 100}%`); }
  };
  if (vol) { vol.oninput = () => setVolume(vol.value / 100); setVolume(settings.get('volume')); }

  function sync() {
    const playing = player.state.playing;
    for (const root of [mini, now]) {
      const play = $('.play-btn', root);
      if (!play) continue;
      if (play.dataset.p !== String(playing)) { play.dataset.p = String(playing); play.innerHTML = icon(playing ? 'pause' : 'play'); }
      play.classList.toggle('playing', playing);
      $('.shuffle-btn', root).classList.toggle('on', settings.get('shuffle'));
      const rep = $('.repeat-btn', root), mode = settings.get('repeat');
      if (rep.dataset.m !== mode) { rep.dataset.m = mode; rep.innerHTML = icon(mode === 'one' ? 'repeatOne' : 'repeat'); }
      rep.classList.toggle('on', mode !== 'off');
    }
    now.classList.toggle('playing', playing);
    document.body.classList.toggle('paused', !playing);
    playingShown = playing;
  }

  function progress() {
    const d = player.duration(), p = player.position(), ratio = d ? clamp(p / d, 0, 1) : 0;
    for (const root of open ? [mini, now] : [mini]) {
      const seek = $('.timeline .seek', root);
      if (!seek || seek.dataset.drag) continue;
      seek.value = ratio * 1000;
      seek.style.setProperty('--p', `${ratio * 100}%`);
      $('.cur', root).textContent = fmtTime(p);
      $('.dur', root).textContent = fmtTime(d);
    }
    $('.thin i', mini).style.width = `${ratio * 100}%`;
  }

  function loop() {
    raf = requestAnimationFrame(loop);
    if (document.hidden || !player.currentId) return;
    progress();
    if (open) view?.lyrics.tick();
  }
  raf = requestAnimationFrame(loop);

  function paintMini(t) {
    mini.hidden = !t;
    if (!t) return;
    const art = artEl(platform, t);
    $('.mini-info', mini).firstElementChild.replaceWith(art);
    $('.mini-info b', mini).textContent = t.title;
    $('.mini-info small', mini).textContent = t.artist;
  }

  function paintNow(t, dir) {
    if (!view || !t) return;
    const cover = view.cover;
    cover.replaceChildren(artEl(platform, t));
    cover.classList.remove('swap-next', 'swap-prev');
    if (dir) { void cover.offsetWidth; cover.classList.add(dir > 0 ? 'swap-next' : 'swap-prev'); }
    const meta = $('.now-meta', now);
    $('h2', meta).textContent = t.title;
    $('p', meta).textContent = `${t.artist} · ${t.album}`;
    meta.classList.remove('swap'); void meta.offsetWidth; meta.classList.add('swap');
    paintHeart();
    view.lyrics.show(t);
    platform.artwork(t).then((url) => {
      if (player.currentId !== t.id || !view) return;
      const bg = el('<div class="backdrop"></div>');
      bg.style.backgroundImage = url ? `url("${url.replace(/"/g, '%22')}")` : `linear-gradient(140deg, hsl(${hashHue(t.album + t.artist)} 60% 40%), transparent 70%)`;
      view.backdrop.replaceWith(bg);
      view.backdrop = bg;
    });
    if (panelMode === 'queue') paintQueue();
  }

  function paintHeart() {
    const b = $('.heart', now);
    if (!b) return;
    const fav = library.favorites.has(player.currentId);
    b.classList.toggle('on', fav);
    b.innerHTML = icon(fav ? 'heart' : 'heartO');
  }

  function paintQueue() {
    if (!view || panelMode !== 'queue') return;
    const q = player.queue;
    const from = Math.max(0, q.index - 20), to = Math.min(q.list.length, from + 200);
    const list = el('<div class="queue"></div>');
    let drag = -1;
    for (let i = from; i < to; i++) {
      const t = library.get(q.list[i]);
      if (!t) continue;
      const row = el(`<div class="row${i === q.index ? ' current' : ''}" draggable="true"><span></span><div style="min-width:0"><div class="t">${esc(t.title)}</div><div class="a">${esc(t.artist)}</div></div><div class="acts"><button class="icon-btn" aria-label="Opciones">${icon('more')}</button></div></div>`);
      const art = artEl(platform, t);
      art.append(el('<span class="eqbars"><b></b><b></b><b></b></span>'));
      row.firstElementChild.replaceWith(art);
      row.onclick = (e) => {
        if (!e.target.closest('.icon-btn')) return player.jump(i);
        menu(t.title, [
          i !== q.index && { icon: 'close', label: 'Quitar de la cola', run: () => player.removeFromQueue(i) },
          i > 0 && { icon: 'prev', label: 'Subir', run: () => player.moveInQueue(i, i - 1) },
          i < q.list.length - 1 && { icon: 'next', label: 'Bajar', run: () => player.moveInQueue(i, i + 1) },
          { icon: 'note', label: 'Más opciones…', run: () => trackMenu(ctx, t) },
        ]);
      };
      row.ondragstart = () => { drag = i; row.classList.add('dragging'); };
      row.ondragend = () => row.classList.remove('dragging');
      row.ondragover = (e) => { e.preventDefault(); row.classList.add('over'); };
      row.ondragleave = () => row.classList.remove('over');
      row.ondrop = (e) => { e.preventDefault(); e.stopPropagation(); if (drag >= 0) player.moveInQueue(drag, i); };
      list.append(row);
    }
    view.panel.replaceChildren(list);
    requestAnimationFrame(() => $('.current', list)?.scrollIntoView({ block: 'center' }));
  }

  function setPanel(mode, visible) {
    panelMode = mode;
    showPanel = visible;
    if (!view) return;
    now.classList.toggle('show-panel', visible);
    for (const b of now.querySelectorAll('[data-panel]')) {
      const wide = matchMedia('(min-width: 900px) and (orientation: landscape)').matches;
      b.classList.toggle('on', b.dataset.panel === (visible || wide ? mode : 'cover'));
    }
    if (mode === 'queue') paintQueue();
    else if (view.panel.firstElementChild !== view.lyrics.root) view.panel.replaceChildren(view.lyrics.root);
  }

  function show(panel = false, mode = panelMode) {
    if (!player.current()) return;
    if (open) return setPanel(mode, panel);
    open = true;
    now.hidden = false;
    now.className = player.state.playing ? 'playing' : '';
    now.innerHTML = `<div class="backdrop"></div><div class="now-wrap">
      <div class="now-head"><button class="icon-btn close" aria-label="Cerrar">${icon('down')}</button>
        <div class="seg"><button data-panel="cover">Carátula</button><button data-panel="lyrics">Letra</button><button data-panel="queue">Cola</button></div>
        <button class="icon-btn more" aria-label="Más">${icon('more')}</button></div>
      <div class="now-body">
        <div class="stage">
          <div class="cover-zone"><div class="cover"></div></div>
          <canvas class="viz"></canvas>
          <div class="now-meta"><div><h2></h2><p></p></div><button class="icon-btn sleep" aria-label="Temporizador">${icon('timer')}</button><button class="icon-btn heart" aria-label="Favorita"></button></div>
          ${timelineHtml()}${controlsHtml()}
        </div>
        <div class="panel"></div>
      </div></div>`;
    view = { backdrop: $('.backdrop', now), cover: $('.cover', now), panel: $('.panel', now), lyrics: createLyricsView(ctx) };
    view.stopViz = createVisualizer($('.viz', now), player, settings);
    if (localStorage.getItem('ikm-vinyl') === '1') view.cover.classList.add('vinyl');
    bindControls(now);
    $('.close', now).onclick = popLayer;
    $('.heart', now).onclick = (e) => ctx.toggleFavorite(player.currentId, e.currentTarget);
    $('.sleep', now).onclick = () => sleepMenu(ctx);
    $('.more', now).onclick = () => {
      const t = player.current();
      menu(t.title, [
        { icon: 'disc', label: view.cover.classList.contains('vinyl') ? 'Carátula normal' : 'Modo vinilo', run: () => { localStorage.setItem('ikm-vinyl', view.cover.classList.toggle('vinyl') ? '1' : '0'); } },
        { icon: 'timer', label: 'Temporizador para dormir', run: () => sleepMenu(ctx) },
        { icon: 'more', label: 'Opciones de la canción', run: () => trackMenu(ctx, t) },
      ]);
    };
    for (const b of now.querySelectorAll('[data-panel]')) b.onclick = () => setPanel(b.dataset.panel === 'cover' ? 'lyrics' : b.dataset.panel, b.dataset.panel !== 'cover');
    gestures(view.cover.parentElement);
    paintNow(player.current(), 0);
    setPanel(mode, panel);
    sync();
    progress();
    pushLayer(hide);
  }

  function gestures(zone) {
    let x = 0, y = 0, on = false;
    zone.style.touchAction = 'none';
    zone.addEventListener('pointerdown', (e) => { x = e.clientX; y = e.clientY; on = true; zone.setPointerCapture(e.pointerId); });
    zone.addEventListener('pointermove', (e) => {
      if (!on) return;
      const dx = e.clientX - x, dy = e.clientY - y;
      view.cover.style.transition = 'none';
      view.cover.style.transform = Math.abs(dx) > Math.abs(dy) ? `translateX(${dx}px) rotate(${dx / 30}deg)` : `translateY(${Math.max(0, dy)}px)`;
    });
    const end = (e) => {
      if (!on) return;
      on = false;
      view.cover.style.transition = view.cover.style.transform = '';
      if (e.type === 'pointercancel') return;
      const dx = e.clientX - x, dy = e.clientY - y;
      if (Math.abs(dx) > 70 && Math.abs(dx) > Math.abs(dy)) dx < 0 ? player.next() : player.jump(player.queue.index - 1);
      else if (dy > 110) popLayer();
      else if (Math.hypot(dx, dy) < 6 && !matchMedia('(min-width: 900px) and (orientation: landscape)').matches) setPanel('lyrics', true);
    };
    zone.addEventListener('pointerup', end);
    zone.addEventListener('pointercancel', end);
  }

  function hide() {
    if (!open) return;
    open = false;
    view.stopViz();
    view.lyrics.destroy();
    view = null;
    now.classList.add('closing');
    setTimeout(() => { if (!open) { now.hidden = true; now.replaceChildren(); } }, 340);
  }

  player.on('track', (t) => {
    const dir = player.queue.index >= lastIndex ? 1 : -1;
    lastIndex = player.queue.index;
    paintMini(t);
    if (!t) { if (open) popLayer(); return; }
    paintNow(t, dir);
  });
  player.on('state', () => { if (player.state.playing !== playingShown) sync(); progress(); });
  player.on('queue', () => { sync(); paintQueue(); });
  library.on('favorites', paintHeart);
  sync();

  return {
    toggleLyrics() { open && showPanel && panelMode === 'lyrics' ? setPanel('lyrics', false) : show(true, 'lyrics'); },
    setVolume,
    repaint() { const t = player.current(); paintMini(t); if (open) paintNow(t, 0); },
    destroy: () => cancelAnimationFrame(raf),
  };
}
