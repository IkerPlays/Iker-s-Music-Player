// Letra sincronizada: resalta, rellena y centra la línea que está sonando.
import { el, ask, sheet, toast } from './dom.js';
import { icon } from './icons.js';
import { escapeHtml as esc, fmtTime } from '../core/util.js';
import { parseLrc, activeIndex, isSynced } from '../lyrics/lrc.js';
import { searchLyrics, guessMeta } from '../lyrics/provider.js';

export function createLyricsView(ctx) {
  const { player, lyrics, settings } = ctx;
  const root = el(`<div style="flex:1;min-height:0;display:flex;flex-direction:column">
    <div class="lyrics"></div>
    <div class="lyrics-bar">
      <button data-a="earlier" title="La letra va tarde: adelantarla">−0,5 s</button>
      <span data-a="source"></span>
      <button data-a="later" title="La letra va adelantada: retrasarla">+0,5 s</button>
      <button data-a="search">Buscar otra</button>
      <button data-a="edit">Editar</button>
    </div></div>`);
  const box = root.firstElementChild;
  let track = null, entry = null, lines = [], nodes = [], active = -2, browsingUntil = 0, token = 0;

  const state = (html) => { const n = el(`<div class="state">${html}</div>`); box.replaceChildren(n); return n; };

  function render() {
    lines = []; nodes = []; active = -2;
    box.dataset.size = settings.get('lyricsSize');
    root.querySelector('[data-a="source"]').textContent = entry?.source || '';
    if (!track) return void state('Sin canción');
    if (!entry) return void state('<div class="dots"><span></span><span></span><span></span></div><p>Buscando la letra…</p>');
    if (entry.instrumental) return void state('♪<br>Canción instrumental');
    if (entry.synced) {
      lines = parseLrc(entry.synced);
      nodes = lines.map((l) => {
        const b = el(`<button class="line">${esc(l.text || '♪')}</button>`);
        b.onclick = () => { browsingUntil = 0; player.seek(Math.max(0, l.t + (entry.offset || 0))); };
        return b;
      });
      if (nodes.length) return void box.replaceChildren(...nodes);
    }
    if (entry.plain) return void box.replaceChildren(el(`<div class="plain">${esc(entry.plain)}</div>`));
    const n = state(entry.offline ? 'Sin conexión. Se buscará cuando vuelva internet.' : entry.disabled ? 'La búsqueda en internet está desactivada en Ajustes.' : 'No se ha encontrado la letra.');
    const retry = el('<button class="btn">Reintentar</button>');
    retry.onclick = () => load(true);
    n.append(el('<br>'), retry);
  }

  async function load(force = false) {
    const my = ++token;
    const t = track;
    entry = null;
    render();
    if (!t) return;
    const r = await lyrics.get(t, { force });
    if (my !== token) return;
    entry = r;
    box.scrollTop = 0;
    render();
  }

  async function update(value) {
    entry = await lyrics.set(track, value);
    render();
  }

  function searchSheet() {
    if (!track) return;
    const t = track, meta = guessMeta(t);
    sheet('Buscar letra', (body, close) => {
      const input = el('<input type="text" placeholder="Artista y título">');
      input.value = `${meta.artist} ${meta.title}`.trim();
      const list = el('<div></div>');
      const go = async () => {
        list.innerHTML = '<p>Buscando…</p>';
        try {
          const found = (await searchLyrics(input.value)).filter((r) => r.syncedLyrics || r.plainLyrics).slice(0, 20);
          list.innerHTML = found.length ? '' : '<p>Sin resultados.</p>';
          for (const r of found) {
            const b = el(`<button class="item">${icon(r.syncedLyrics ? 'timer' : 'lyrics')}<span><b>${esc(r.trackName)}</b><br><small>${esc(r.artistName)} · ${fmtTime(r.duration)} · ${r.syncedLyrics ? 'sincronizada' : 'sin sincronizar'}</small></span></button>`);
            b.onclick = () => close(async () => {
              entry = await lyrics.set(t, { synced: r.syncedLyrics || null, plain: r.plainLyrics || null, source: 'LRCLIB', offset: 0 });
              if (track?.id === t.id) render();
            });
            list.append(b);
          }
        } catch { list.innerHTML = '<p>No se pudo conectar. Revisa internet.</p>'; }
      };
      input.addEventListener('keydown', (e) => { if (e.key === 'Enter') go(); });
      const b = el('<div class="row-end"><button class="btn primary">Buscar</button></div>');
      b.firstElementChild.onclick = go;
      body.append(input, b, list);
      go();
    });
  }

  root.addEventListener('click', async (e) => {
    const a = e.target.closest('[data-a]')?.dataset.a;
    if (!a || !track) return;
    if ((a === 'earlier' || a === 'later') && entry?.synced) {
      const offset = Math.round(((entry.offset || 0) + (a === 'later' ? 0.5 : -0.5)) * 10) / 10;
      await update({ ...entry, offset });
      toast(`Desfase de la letra: ${offset > 0 ? '+' : ''}${offset} s`);
    }
    if (a === 'search') searchSheet();
    if (a === 'edit') {
      const t = track;
      const text = await ask('Editar letra (texto o formato LRC)', { value: entry?.synced || entry?.plain || '', multiline: true });
      if (text === null || track !== t) return;
      if (!text.trim()) { await lyrics.remove(t); return load(); }
      update({ synced: isSynced(text) ? text : null, plain: isSynced(text) ? null : text, source: 'Editada', offset: 0 });
    }
  });

  const browse = () => { browsingUntil = performance.now() + 3500; box.classList.add('browsing'); };
  box.addEventListener('wheel', browse, { passive: true });
  box.addEventListener('touchmove', browse, { passive: true });
  const offLyrics = settings.on('lyricsSize', render);

  return {
    root,
    show(t) { if (t?.id === track?.id && entry) return; track = t; load(); },
    tick() {
      if (!lines.length || !box.clientHeight) return;
      const now = performance.now(), browsing = now < browsingUntil;
      if (!browsing) box.classList.remove('browsing');
      const time = player.position() - (entry.offset || 0);
      const i = activeIndex(lines, time);
      if (i !== active) {
        active = i;
        nodes.forEach((n, k) => { n.classList.toggle('on', k === i); n.classList.toggle('past', k < i); n.classList.toggle('near', Math.abs(k - i) === 1); });
      }
      if (i >= 0) {
        const end = lines[i + 1]?.t ?? lines[i].t + 5;
        const span = Math.max(0.3, Math.min(end - lines[i].t, 7) * 0.9);
        nodes[i].style.setProperty('--p', `${Math.min(100, ((time - lines[i].t) / span) * 100)}%`);
      }
      if (!browsing) {
        const n = nodes[Math.max(0, i)];
        const target = n.offsetTop - box.offsetTop - box.clientHeight * 0.38 + n.offsetHeight / 2;
        const diff = target - box.scrollTop;
        if (Math.abs(diff) > 1) box.scrollTop += Math.abs(diff) > box.clientHeight * 2 || document.body.classList.contains('no-anim') ? diff : diff * 0.12 + Math.sign(diff);
      }
    },
    destroy() { token++; offLyrics(); },
  };
}
