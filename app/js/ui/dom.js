import { icon } from './icons.js';
import { escapeHtml as esc, hashHue } from '../core/util.js';

export const $ = (sel, root = document) => root.querySelector(sel);
export const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

export function el(html) {
  const t = document.createElement('template');
  t.innerHTML = html.trim();
  return t.content.firstElementChild;
}

/** Carátula con degradado de reserva; la imagen real llega cuando está lista. */
export function artEl(platform, track, fallback = 'note') {
  const node = el(`<div class="art" style="--ah:${hashHue(track ? track.album + track.artist : 'x')}">${icon(fallback)}</div>`);
  if (track) {
    platform.artwork(track).then((url) => {
      if (!url) return;
      const img = new Image();
      img.alt = '';
      img.decoding = 'async';
      img.onload = () => node.append(img);
      img.src = url;
    });
  }
  return node;
}

export function toast(text) {
  const t = el(`<div class="toast">${esc(text)}</div>`);
  document.getElementById('toasts').append(t);
  setTimeout(() => t.remove(), 3200);
}

// Capas (reproductor, hojas, detalles) enlazadas al historial: así funciona el botón «atrás».
const layers = [];
export function pushLayer(close) {
  layers.push(close);
  history.pushState({ depth: layers.length }, '');
}
export const popLayer = () => history.back();
window.addEventListener('popstate', () => { layers.pop()?.(); });
export const layerDepth = () => layers.length;

/** Hoja inferior. `build(body, close)` añade el contenido. */
export function sheet(title, build) {
  const scrim = el(`<div class="scrim"><div class="sheet" role="dialog" aria-modal="true"><h2>${esc(title)}</h2></div></div>`);
  const body = scrim.firstElementChild;
  let after = null, open = true;
  const remove = () => { open = false; scrim.remove(); if (after) setTimeout(after, 0); };
  // close(fn): cierra y ejecuta fn después de que el historial se haya actualizado.
  const close = (fn) => { if (!open) return; after = typeof fn === 'function' ? fn : null; popLayer(); };
  scrim.addEventListener('click', (e) => { if (e.target === scrim) close(); });
  build(body, close);
  document.getElementById('sheets').append(scrim);
  pushLayer(remove);
  return close;
}

export function menu(title, items) {
  sheet(title, (body, close) => {
    for (const it of items.filter(Boolean)) {
      const b = el(`<button class="item${it.on ? ' on' : ''}">${icon(it.icon || 'note')}<span>${esc(it.label)}</span></button>`);
      b.onclick = () => close(it.run);
      body.append(b);
    }
  });
}

export function ask(title, { value = '', placeholder = '', ok = 'Guardar', multiline = false } = {}) {
  return new Promise((resolve) => {
    let result = null;
    sheet(title, (body, close) => {
      const input = el(multiline ? '<textarea></textarea>' : '<input type="text">');
      input.value = value;
      input.placeholder = placeholder;
      const row = el(`<div class="row-end"><button class="btn">Cancelar</button><button class="btn primary">${esc(ok)}</button></div>`);
      const [no, yes] = row.children;
      no.onclick = () => close(() => resolve(null));
      yes.onclick = () => { result = input.value; close(() => resolve(result)); };
      if (!multiline) input.addEventListener('keydown', (e) => { if (e.key === 'Enter') yes.click(); });
      body.append(input, row);
      setTimeout(() => input.focus(), 250);
    });
  });
}

/** Onda al pulsar en cualquier botón. */
export function installRipples() {
  document.addEventListener('pointerdown', (e) => {
    const host = e.target.closest('.btn, .icon-btn, .nav, .play-btn, .sheet .item, .row');
    if (!host || document.body.classList.contains('no-anim')) return;
    const r = host.getBoundingClientRect();
    const size = Math.hypot(r.width, r.height) * 2;
    const dot = el(`<span class="ripple" style="width:${size}px;height:${size}px;left:${e.clientX - r.left - size / 2}px;top:${e.clientY - r.top - size / 2}px"></span>`);
    host.append(dot);
    setTimeout(() => dot.remove(), 600);
  });
}

export function heartBurst(from) {
  const r = from.getBoundingClientRect();
  for (let i = 0; i < 9; i++) {
    const a = (Math.PI * 2 * i) / 9, d = 45 + Math.random() * 35;
    const h = el(`<span class="burst" style="left:${r.left + r.width / 2 - 11}px;top:${r.top + r.height / 2 - 11}px;--dx:${Math.cos(a) * d}px;--dy:${Math.sin(a) * d}px">${icon('heart')}</span>`);
    document.body.append(h);
    setTimeout(() => h.remove(), 850);
  }
}
