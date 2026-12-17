// Pantallas de la biblioteca.
import { $, el, artEl, menu, ask, pushLayer, popLayer } from './dom.js';
import { icon } from './icons.js';
import { escapeHtml as esc, norm } from '../core/util.js';
import { SORTS } from '../core/library.js';
import { trackList, addToPlaylist } from './tracklist.js';
import { settingsView } from './settings.js';

export const SECTIONS = [
  ['favorites', 'Favoritas', 'heart'], ['playlists', 'Listas', 'list'], ['songs', 'Canciones', 'note'],
  ['albums', 'Álbumes', 'disc'], ['artists', 'Artistas', 'person'], ['folders', 'Carpetas', 'folder'],
];

const plural = (n) => `${n} ${n === 1 ? 'canción' : 'canciones'}`;

function playButtons(ctx, tracks) {
  const bar = el(`<div class="toolbar"><span class="count">${plural(tracks.length)}</span></div>`);
  if (!tracks.length) return bar;
  const shuffle = el(`<button class="btn">${icon('shuffle')}Aleatorio</button>`);
  const play = el(`<button class="btn primary">${icon('play')}Reproducir</button>`);
  shuffle.onclick = () => ctx.player.playList(tracks, -1, { shuffle: true });
  play.onclick = () => ctx.player.playList(tracks, 0, { shuffle: false });
  bar.append(shuffle, play);
  return bar;
}

function empty(title, text, button) {
  const node = el(`<div class="empty"><div class="big">${icon('note')}</div><h2>${esc(title)}</h2><p>${esc(text)}</p></div>`);
  if (button) node.append(button);
  return node;
}

function addMusicButton(ctx) {
  const b = el(`<button class="btn primary">${icon('plus')}Añadir música</button>`);
  b.onclick = () => ctx.addSource();
  return b;
}

function grid(ctx, items, { round = false, fallback = 'disc' } = {}) {
  const g = el('<div class="grid"></div>');
  let shown = 0;
  const more = () => {
    for (const [i, it] of items.slice(shown, shown + 80).entries()) {
      const card = el(`<button class="card${round ? ' round' : ''}" style="--i:${Math.min(i, 16)}"><b>${esc(it.name)}</b><small>${esc(it.sub ?? plural(it.tracks.length))}</small></button>`);
      card.prepend(artEl(ctx.platform, it.tracks[0], fallback));
      card.onclick = it.open;
      card.oncontextmenu = (e) => { e.preventDefault(); it.context?.(); };
      g.append(card);
    }
    shown += 80;
  };
  more();
  const sentinel = el('<div></div>');
  const io = new IntersectionObserver(([e]) => { if (e.isIntersecting && shown < items.length) more(); }, { root: $('#view'), rootMargin: '600px' });
  const wrap = el('<div></div>');
  wrap.append(g, sentinel);
  io.observe(sentinel);
  ctx.viewSignal.addEventListener('abort', () => io.disconnect());
  return wrap;
}

function detail(ctx, root, { title, sub, tracks, round, playlist }) {
  const hero = el(`<div class="hero"><div><h2>${esc(title)}</h2><p>${esc(sub || '')}</p></div></div>`);
  const art = artEl(ctx.platform, tracks[0], playlist ? 'list' : 'disc');
  if (round) art.style.borderRadius = '50%';
  hero.prepend(art);
  const bar = playButtons(ctx, tracks);
  const add = el(`<button class="icon-btn" aria-label="Añadir a lista">${icon('plus')}</button>`);
  add.onclick = () => addToPlaylist(ctx, tracks);
  if (tracks.length && !playlist) bar.append(add);
  hero.lastElementChild.append(bar);
  root.append(hero);
  if (tracks.length) root.append(trackList(ctx, tracks, $('#view'), { playlist }));
  else root.append(empty('Lista vacía', 'Usa el menú ⋮ de una canción para añadirla aquí.'));
}

export function renderView(ctx, route) {
  const { library } = ctx;
  const root = el('<div></div>');
  const titles = { songs: 'Canciones', favorites: 'Favoritas', playlists: 'Listas', albums: 'Álbumes', artists: 'Artistas', folders: 'Carpetas', settings: 'Ajustes', search: 'Buscar' };
  let title = titles[route.name] || '';

  if (route.name === 'settings') root.append(settingsView(ctx));
  else if (route.name === 'search') {
    const found = library.search(route.query);
    root.append(playButtons(ctx, found));
    root.append(found.length ? trackList(ctx, found, $('#view')) : empty('Sin resultados', `No hay nada con «${route.query}».`));
  } else if (!library.tracks.size && !['playlists', 'source'].includes(route.name)) {
    root.append(empty('Tu música, aquí', ctx.scanning ? 'Buscando canciones…' : 'Añade una carpeta o conecta un USB y aparecerá sola.', addMusicButton(ctx)));
  } else if (route.name === 'songs') {
    const sort = ctx.settings.get('sort');
    const tracks = library.all(sort);
    const bar = playButtons(ctx, tracks);
    const b = el(`<button class="btn">${esc(SORTS[sort][0])} ${icon('down')}</button>`);
    b.onclick = () => menu('Ordenar por', Object.entries(SORTS).map(([k, [label]]) => ({ label, on: k === sort, icon: 'list', run: () => { ctx.settings.set('sort', k); ctx.refresh(); } })));
    bar.insertBefore(b, bar.children[1] || null);
    root.append(bar, trackList(ctx, tracks, $('#view')));
  } else if (route.name === 'favorites') {
    const tracks = library.ofIds([...library.favorites]);
    root.append(playButtons(ctx, tracks));
    root.append(tracks.length ? trackList(ctx, tracks, $('#view')) : empty('Sin favoritas todavía', 'Pulsa el corazón en las canciones que más te gusten.'));
  } else if (route.name === 'playlists') {
    const create = el(`<div class="toolbar"><span class="count">${library.playlists.length} listas</span><button class="btn primary">${icon('plus')}Nueva lista</button></div>`);
    create.lastElementChild.onclick = async () => {
      const name = await ask('Nueva lista', { placeholder: 'Nombre de la lista', ok: 'Crear' });
      if (name?.trim()) library.createPlaylist(name.trim());
    };
    const items = [
      { name: 'Recientes', tracks: library.recent(), open: () => ctx.navigate({ name: 'smart', key: 'recent' }) },
      { name: 'Más reproducidas', tracks: library.mostPlayed(), open: () => ctx.navigate({ name: 'smart', key: 'most' }) },
      ...library.playlists.map((p) => ({
        name: p.name, tracks: library.ofIds(p.tracks),
        open: () => ctx.navigate({ name: 'playlist', key: p.id }),
        context: () => menu(p.name, [
          { icon: 'list', label: 'Cambiar nombre', run: async () => { const n = await ask('Cambiar nombre', { value: p.name }); if (n?.trim()) library.updatePlaylist(p.id, { name: n.trim() }); } },
          { icon: 'trash', label: 'Eliminar lista', run: () => library.deletePlaylist(p.id) },
        ]),
      })),
    ];
    root.append(create, grid(ctx, items, { fallback: 'list' }));
  } else if (['albums', 'artists', 'folders'].includes(route.name)) {
    const kind = route.name.slice(0, -1);
    const items = library.group(kind).map((g) => ({
      ...g, sub: kind === 'album' ? g.sub : plural(g.tracks.length),
      open: () => ctx.navigate({ name: kind, key: g.key }),
    }));
    root.append(grid(ctx, items, { round: kind === 'artist', fallback: { album: 'disc', artist: 'person', folder: 'folder' }[kind] }));
  } else if (['album', 'artist', 'folder'].includes(route.name)) {
    const g = library.group(route.name).find((x) => x.key === route.key);
    title = { album: 'Álbum', artist: 'Artista', folder: 'Carpeta' }[route.name];
    if (g) detail(ctx, root, { title: g.name, sub: g.sub, tracks: g.tracks, round: route.name === 'artist' });
    else root.append(empty('Ya no está', 'Puede que se haya desconectado el USB.'));
  } else if (route.name === 'source') {
    const s = library.sources.find((x) => x.id === route.key);
    title = s?.kind === 'usb' ? 'USB' : 'Carpeta';
    const tracks = library.cachedFor(route.key).slice().sort(SORTS.title[1]);
    if (s && tracks.length) detail(ctx, root, { title: s.name, sub: s.path, tracks });
    else root.append(empty(s ? s.name : 'Ya no está', !s ? 'El USB se ha desconectado.' : ctx.scanning ? 'Buscando canciones…' : 'No hay canciones aquí.'));
  } else if (route.name === 'smart') {
    title = 'Lista';
    detail(ctx, root, { title: route.key === 'recent' ? 'Recientes' : 'Más reproducidas', tracks: route.key === 'recent' ? library.recent() : library.mostPlayed() });
  } else if (route.name === 'playlist') {
    const p = library.playlists.find((x) => x.id === route.key);
    title = 'Lista';
    if (p) detail(ctx, root, { title: p.name, tracks: library.ofIds(p.tracks), playlist: p });
  }
  return { title, node: root };
}

/** Enrutador: secciones raíz + detalles apilados (con botón atrás). */
export function createRouter(ctx) {
  const view = $('#view'), top = $('#top');
  const tabs = $('#tabs'), side = $('#side');
  let route = { name: ctx.settings.get('tab') }, abort = new AbortController();
  const stack = [];
  let query = '';

  function render(animate = true) {
    const scroll = view.scrollTop;
    abort.abort();
    abort = new AbortController();
    ctx.viewSignal = abort.signal;
    const current = query ? { name: 'search', query } : route;
    const { title, node } = renderView(ctx, current);
    view.replaceChildren(node);
    view.classList.remove('enter');
    if (animate) { void view.offsetWidth; view.classList.add('enter'); view.scrollTop = 0; }
    else view.scrollTop = scroll;
    const h1 = $('h1', top);
    if (h1.textContent !== title) h1.replaceWith(el(`<h1>${esc(title)}</h1>`));
    $('.back', top).hidden = !stack.length;
    for (const b of [...tabs.children, ...side.querySelectorAll('[data-route]')]) b.classList.toggle('on', b.dataset.route === (stack[0]?.name || route.name));
    $('.on', tabs)?.scrollIntoView({ inline: 'center', block: 'nearest' });
  }

  function navigate(to) {
    stack.push(route);
    route = to;
    pushLayer(() => { route = stack.pop() || route; render(); });
    render();
  }
  function root(name) {
    const depth = stack.length;
    const go = () => { route = { name }; if (name !== 'settings') ctx.settings.set('tab', name); clearSearch(); render(); };
    if (!depth) return go();
    let left = depth;
    const onPop = () => { if (--left === 0) { window.removeEventListener('popstate', onPop); go(); } };
    window.addEventListener('popstate', onPop);
    history.go(-depth);
  }
  function clearSearch() { query = ''; $('input', top).value = ''; top.classList.remove('searching'); }

  top.innerHTML = `<button class="icon-btn back" aria-label="Atrás" hidden>${icon('back')}</button><h1></h1>
    <label class="search">${icon('search')}<input type="search" placeholder="Buscar" aria-label="Buscar"></label>
    <button class="icon-btn add" aria-label="Añadir música">${icon('plus')}</button>
    <button class="icon-btn gear" aria-label="Ajustes">${icon('settings')}</button>`;
  $('.back', top).onclick = popLayer;
  $('.add', top).onclick = () => ctx.addSource();
  $('.gear', top).onclick = () => root('settings');
  let timer;
  $('input', top).addEventListener('input', (e) => {
    clearTimeout(timer);
    timer = setTimeout(() => { query = norm(e.target.value) ? e.target.value.trim() : ''; render(false); view.scrollTop = 0; }, 140);
  });
  $('input', top).addEventListener('focus', () => top.classList.add('searching'));
  $('input', top).addEventListener('blur', () => { if (!query) top.classList.remove('searching'); });

  for (const [name, label] of SECTIONS) {
    const b = el(`<button data-route="${name}">${label}</button>`);
    b.onclick = () => root(name);
    tabs.append(b);
  }

  function renderSide() {
    side.innerHTML = '<div class="brand"><img src="img/icon.png" alt="">Iker\'s Music</div>';
    const nav = (ic, label, onclick, name) => {
      const b = el(`<button class="nav">${icon(ic)}<span>${esc(label)}</span></button>`);
      if (name) b.dataset.route = name;
      b.onclick = onclick;
      side.append(b);
      return b;
    };
    for (const [name, label, ic] of SECTIONS) nav(ic, label, () => root(name), name);
    side.append(el('<div class="side-title">Dispositivos y carpetas</div>'));
    for (const s of ctx.library.sources) {
      nav(s.kind === 'usb' ? 'usb' : s.kind === 'device' ? 'device' : 'folder', s.name, () => ctx.openSource(s));
    }
    nav('plus', 'Añadir carpeta o USB', () => ctx.addSource());
    side.append(el('<div class="side-grow"></div>'));
    nav('settings', 'Ajustes', () => root('settings'), 'settings');
  }
  renderSide();

  return {
    render,
    refresh: (animate = false) => { renderSide(); render(animate); },
    navigate,
    root,
    get route() { return route; },
  };
}
