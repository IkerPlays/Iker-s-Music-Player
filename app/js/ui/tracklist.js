// Lista de canciones virtualizada (aguanta bibliotecas de miles de canciones) y menú de canción.
import { el, artEl, menu, ask, sheet, toast } from './dom.js';
import { icon } from './icons.js';
import { escapeHtml as esc, fmtTime } from '../core/util.js';

const H = 62;

export function trackRow(ctx, t, onPlay, extra = {}) {
  const fav = ctx.library.favorites.has(t.id);
  const row = el(`<div class="row" tabindex="0" data-id="${esc(t.id)}">
    <span></span>
    <div style="min-width:0"><div class="t">${esc(t.title)}</div><div class="a">${esc(t.artist)}</div></div>
    <div class="al">${esc(t.album)}</div>
    <div class="d">${t.duration ? fmtTime(t.duration) : ''}</div>
    <div class="acts"><button class="icon-btn fav${fav ? ' heart on' : ''}" aria-label="Favorita">${icon(fav ? 'heart' : 'heartO')}</button><button class="icon-btn menu" aria-label="Más opciones">${icon('more')}</button></div>
  </div>`);
  const art = artEl(ctx.platform, t);
  art.append(el('<span class="eqbars"><b></b><b></b><b></b><b></b></span>'));
  row.firstElementChild.replaceWith(art);
  row.classList.toggle('current', ctx.player.currentId === t.id);
  row.addEventListener('click', (e) => {
    if (e.target.closest('.fav')) return ctx.toggleFavorite(t.id, e.target.closest('.fav'));
    if (e.target.closest('.menu')) return trackMenu(ctx, t, extra);
    onPlay();
  });
  row.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target === row) onPlay(); });
  row.addEventListener('contextmenu', (e) => { e.preventDefault(); trackMenu(ctx, t, extra); });
  return row;
}

export function trackList(ctx, tracks, scroller, extra = {}) {
  const box = el(`<div class="vlist" style="height:${tracks.length * H}px"></div>`);
  const rendered = new Map();
  let first = true;
  function draw() {
    if (!box.isConnected) return;
    const top = scroller.getBoundingClientRect().top - box.getBoundingClientRect().top;
    const from = Math.max(0, Math.floor(top / H) - 6);
    const to = Math.min(tracks.length, Math.ceil((top + scroller.clientHeight) / H) + 8);
    for (const [i, node] of rendered) if (i < from || i >= to) { node.remove(); rendered.delete(i); }
    for (let i = from; i < to; i++) {
      if (rendered.has(i)) continue;
      const row = trackRow(ctx, tracks[i], () => ctx.player.playList(tracks, i), extra);
      row.style.top = `${i * H}px`;
      if (first && i < 14) { row.classList.add('fresh'); row.style.animationDelay = `${i * 26}ms`; }
      rendered.set(i, row);
      box.append(row);
    }
    first = false;
  }
  scroller.addEventListener('scroll', draw, { passive: true, signal: ctx.viewSignal });
  window.addEventListener('resize', draw, { signal: ctx.viewSignal });
  requestAnimationFrame(draw);
  return box;
}

export function addToPlaylist(ctx, tracks) {
  const ids = tracks.map((t) => t.id);
  menu('Añadir a la lista', [
    { icon: 'plus', label: 'Nueva lista…', run: async () => {
      const name = await ask('Nueva lista', { placeholder: 'Nombre de la lista', ok: 'Crear' });
      if (name?.trim()) { ctx.library.createPlaylist(name.trim(), ids); toast('Lista creada'); }
    } },
    ...ctx.library.playlists.map((p) => ({ icon: 'list', label: p.name, run: () => {
      ctx.library.updatePlaylist(p.id, { tracks: [...p.tracks, ...ids.filter((i) => !p.tracks.includes(i))] });
      toast(`Añadido a ${p.name}`);
    } })),
  ]);
}

export function trackMenu(ctx, t, extra = {}) {
  const fav = ctx.library.favorites.has(t.id);
  menu(`${t.title} · ${t.artist}`, [
    { icon: 'next', label: 'Reproducir a continuación', run: () => { ctx.player.playNext([t]); toast('Sonará a continuación'); } },
    { icon: 'queue', label: 'Añadir a la cola', run: () => { ctx.player.addToQueue([t]); toast('Añadida a la cola'); } },
    { icon: 'list', label: 'Añadir a una lista…', run: () => addToPlaylist(ctx, [t]) },
    { icon: fav ? 'heart' : 'heartO', label: fav ? 'Quitar de favoritas' : 'Añadir a favoritas', run: () => ctx.toggleFavorite(t.id) },
    { icon: 'disc', label: 'Ir al álbum', run: () => ctx.openGroup('album', t) },
    { icon: 'person', label: 'Ir al artista', run: () => ctx.openGroup('artist', t) },
    extra.playlist && { icon: 'trash', label: 'Quitar de esta lista', run: () => ctx.library.updatePlaylist(extra.playlist.id, { tracks: extra.playlist.tracks.filter((i) => i !== t.id) }) },
    ctx.platform.reveal && { icon: 'folder', label: 'Mostrar en la carpeta', run: () => ctx.platform.reveal(t) },
    { icon: 'note', label: 'Información', run: () => sheet('Información', (body) => {
      const rows = [['Título', t.title], ['Artista', t.artist], ['Álbum', t.album], ['Duración', fmtTime(t.duration)], ['Año', t.year], ['Género', t.genre], ['Carpeta', t.folder], ['Tamaño', t.size ? `${(t.size / 1048576).toFixed(1)} MB` : '']];
      for (const [k, v] of rows) if (v) body.append(el(`<p><b>${k}:</b> ${esc(v)}</p>`));
    }) },
  ]);
}
