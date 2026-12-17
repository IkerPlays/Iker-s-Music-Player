import { el, sheet, toast, menu } from './dom.js';
import { icon } from './icons.js';
import { escapeHtml as esc } from '../core/util.js';
import { EQ_BANDS } from '../platform/html-engine.js';

const HUES = [252, 210, 172, 130, 40, 12, 335];

export function sleepMenu(ctx) {
  const items = [15, 30, 45, 60, 90].map((m) => ({ icon: 'timer', label: `${m} minutos`, run: () => { ctx.player.sleep(m); toast(`Se apagará en ${m} minutos`); } }));
  menu('Temporizador para dormir', [
    ...items,
    { icon: 'note', label: 'Al terminar esta canción', run: () => { ctx.player.sleep('track'); toast('Parará al terminar la canción'); } },
    ctx.player.sleepUntil && { icon: 'close', label: 'Desactivar temporizador', run: () => { ctx.player.sleep(0); toast('Temporizador desactivado'); } },
  ]);
}

export function settingsView(ctx) {
  const { settings, platform, library, lyrics, updates } = ctx;
  const root = el('<div class="settings"></div>');
  let n = 0;
  const group = (title) => {
    const g = el(`<div class="group" style="--i:${n++}"><h3>${title}</h3></div>`);
    root.append(g);
    return g;
  };
  const row = (g, title, sub, ...controls) => {
    const r = el(`<div class="setting"><div>${esc(title)}<small>${esc(sub || '')}</small></div></div>`);
    r.append(...controls);
    g.append(r);
    return r;
  };
  const btn = (label, run, ic) => { const b = el(`<button class="btn">${ic ? icon(ic) : ''}${esc(label)}</button>`); b.onclick = run; return b; };
  const toggle = (key, after) => {
    const c = el('<input type="checkbox" class="switch">');
    c.checked = !!settings.get(key);
    c.onchange = () => { settings.set(key, c.checked); after?.(c.checked); };
    return c;
  };
  const seg = (key, options, after) => {
    const s = el('<div class="seg"></div>');
    for (const [v, label] of options) {
      const b = el(`<button class="${settings.get(key) === v ? 'on' : ''}">${label}</button>`);
      b.onclick = () => { settings.set(key, v); [...s.children].forEach((x) => x.classList.toggle('on', x === b)); after?.(v); };
      s.append(b);
    }
    return s;
  };

  const src = group('Música y USB');
  for (const s of library.sources) {
    const count = library.cachedFor(s.id).length;
    const controls = [btn('Actualizar', () => ctx.scanSource(s), 'refresh')];
    if (s.kind !== 'device' && !s.auto) controls.push(btn('Quitar', () => ctx.removeSource(s), 'trash'));
    row(src, s.name, `${s.needsAccess ? 'Toca «Actualizar» para dar acceso' : `${count} canciones`}${s.path ? ` · ${s.path}` : ''}`, ...controls);
  }
  row(src, 'Añadir carpeta o USB', 'También puedes conectar un pendrive y se detecta solo.', btn('Añadir', () => ctx.addSource(), 'plus'));

  const look = group('Apariencia');
  row(look, 'Tema', '', seg('theme', [['dark', 'Oscuro'], ['light', 'Claro'], ['auto', 'Sistema']]));
  const sw = el('<div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center"></div>');
  for (const h of ['auto', ...HUES]) {
    const b = h === 'auto' ? el('<button class="swatch" title="Según la carátula" style="background:conic-gradient(#f66,#fd5,#5e8,#5cf,#c6f,#f66)"></button>')
      : el(`<button class="swatch" style="background:hsl(${h} 85% 65%)" aria-label="Color ${h}"></button>`);
    b.classList.toggle('on', settings.get('accent') === h);
    b.onclick = () => { settings.set('accent', h); [...sw.children].forEach((x) => x.classList.toggle('on', x === b)); };
    sw.append(b);
  }
  row(look, 'Color', 'El primero cambia según la carátula.', sw);
  row(look, 'Animaciones', '', toggle('animations'));
  row(look, 'Visualizador de audio', '', toggle('visualizer'));

  const ly = group('Letras');
  row(ly, 'Buscar letras en internet', 'Sincronizadas, desde lrclib.net. Solo se envían título, artista, álbum y duración.', toggle('onlineLyrics'));
  row(ly, 'Tamaño de la letra', '', seg('lyricsSize', [['s', 'Pequeña'], ['m', 'Normal'], ['l', 'Grande']]));
  const status = el('<small></small>');
  const dl = btn(lyrics.bulk ? 'Parar' : 'Descargar todas', async () => {
    if (lyrics.bulk) { lyrics.cancelBulk(); dl.textContent = 'Descargar todas'; return; }
    if (!settings.get('onlineLyrics')) return toast('Activa primero la búsqueda en internet');
    dl.textContent = 'Parar';
    const r = await lyrics.downloadAll(library.all(), (p) => { status.textContent = `${p.done}/${p.total} · ${p.found} con letra`; });
    dl.textContent = 'Descargar todas';
    if (r) toast(`Letras: ${r.found} de ${r.total}`);
  });
  const dlRow = row(ly, 'Letras sin conexión', 'Guarda las letras de toda tu biblioteca.', dl);
  dlRow.firstElementChild.append(status);
  row(ly, 'Borrar letras guardadas', '', btn('Borrar', async () => { await lyrics.clear(); toast('Letras borradas'); }, 'trash'));

  const sound = group('Sonido');
  const eq = el('<div class="eq"></div>');
  const applyEq = () => ctx.player.engine.setEq(settings.get('eqOn') ? settings.get('eq') : null);
  EQ_BANDS.forEach((f, i) => {
    const col = el(`<label><input type="range" min="-12" max="12" step="1" value="${settings.get('eq')[i]}"><div>${f >= 1000 ? `${f / 1000}k` : f} Hz</div></label>`);
    col.firstElementChild.oninput = (e) => {
      const gains = [...settings.get('eq')];
      gains[i] = Number(e.target.value);
      settings.set('eq', gains);
      applyEq();
    };
    eq.append(col);
  });
  row(sound, 'Ecualizador', '', toggle('eqOn', applyEq));
  row(sound, 'Ajustar bandas', 'De −12 a +12 dB', btn('Restablecer', () => { settings.set('eq', [0, 0, 0, 0, 0]); eq.querySelectorAll('input').forEach((x) => { x.value = 0; }); applyEq(); }));
  sound.append(eq);
  row(sound, 'Temporizador para dormir', '', btn('Elegir', () => sleepMenu(ctx), 'timer'));

  const up = group('Actualizaciones');
  const state = el('<small></small>');
  const v = row(up, 'Versión', '', btn('Buscar actualización', () => updates.check(true), 'refresh'));
  v.firstElementChild.append(state);
  const show = () => { state.textContent = `${updates.current || '—'}${updates.message ? ` · ${updates.message}` : ''}`; };
  show();
  const off = updates.on('status', show);
  ctx.viewSignal.addEventListener('abort', off);
  row(up, 'Buscar automáticamente', 'Al abrir la app y cada pocas horas.', toggle('autoUpdate'));

  const about = group('Acerca de');
  row(about, "Iker's Music Player", "© Iker's Studio", btn('Atajos', () => sheet('Atajos de teclado', (b) => {
    for (const [k, d] of [['Espacio', 'Reproducir / pausa'], ['← →', 'Retroceder / avanzar 5 s'], ['Ctrl + ← →', 'Anterior / siguiente'], ['↑ ↓', 'Volumen'], ['L', 'Letra'], ['F', 'Buscar'], ['Esc', 'Atrás']]) b.append(el(`<p><b>${k}</b> — ${d}</p>`));
  })));
  if (platform.name === 'web') row(about, 'Modo navegador', 'Las canciones no se guardan al cerrar.');
  return root;
}
