const { app, BrowserWindow, ipcMain, dialog, protocol, shell, nativeTheme } = require('electron');
const path = require('node:path');
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const { Readable } = require('node:stream');
const scanner = require('./scanner');
const { watchUsb } = require('./usb');
const { createUpdater } = require('./updater');

protocol.registerSchemesAsPrivileged([{ scheme: 'ikm', privileges: { standard: true, secure: true, supportFetchAPI: true, stream: true, codeCache: true } }]);
if (process.env.IKM_DATA) app.setPath('userData', process.env.IKM_DATA);
app.commandLine.appendSwitch('autoplay-policy', 'no-user-gesture-required');

const APP_DIR = path.join(__dirname, '..', 'app');
const MIME = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.json': 'application/json',
  '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.webp': 'image/webp', '.svg': 'image/svg+xml',
  '.mp3': 'audio/mpeg', '.m4a': 'audio/mp4', '.m4b': 'audio/mp4', '.aac': 'audio/aac', '.flac': 'audio/flac', '.wav': 'audio/wav',
  '.ogg': 'audio/ogg', '.oga': 'audio/ogg', '.opus': 'audio/ogg', '.webm': 'audio/webm',
};

let win = null, folders = [], usb = [], updater = null;
const allowed = new Set(); // únicos archivos que la interfaz puede leer
let opened = [];

const coverDir = () => path.join(app.getPath('userData'), 'covers');
const configFile = () => path.join(app.getPath('userData'), 'sources.json');
const toUrl = (file) => { allowed.add(file); return `ikm://app/media/${encodeURIComponent(file)}`; };
const coverUrl = (name) => `ikm://app/cover/${encodeURIComponent(name)}`;

function loadConfig() {
  try { folders = JSON.parse(fs.readFileSync(configFile(), 'utf8')).folders || []; }
  catch {
    // Primera vez: la carpeta Música del usuario.
    try { folders = [folderSource(app.getPath('music'))]; saveConfig(); } catch { folders = []; }
  }
}
const saveConfig = () => fs.writeFileSync(configFile(), JSON.stringify({ folders }, null, 2));
const folderSource = (dir) => ({ id: `folder:${dir}`, kind: 'folder', path: dir, name: path.basename(dir) || dir });
const usbSource = (d) => ({ id: `usb:${d.path}|${d.name}`, kind: 'usb', auto: true, path: d.path, name: d.name });
const sources = () => [...folders, ...usb].map((s) => ({ ...s, available: fs.existsSync(s.path) }));
const send = (channel, data) => win?.webContents.send(`ikm:${channel}`, data);

// Las canciones guardadas en caché deben poder reproducirse antes de reescanear.
const inSources = (file) => sources().some((s) => {
  const rel = path.relative(s.path, file);
  return rel && !rel.startsWith('..') && !path.isAbsolute(rel);
});

function addFolder(dir) {
  if (folders.some((f) => f.path === dir)) return folders.find((f) => f.path === dir);
  const source = folderSource(dir);
  folders.push(source);
  saveConfig();
  return source;
}

async function serve(request) {
  const url = new URL(request.url);
  let file = null;
  const rest = decodeURIComponent(url.pathname.replace(/^\/(media|cover)\//, ''));
  if (url.pathname.startsWith('/media/')) file = allowed.has(rest) ? rest : null;
  else if (url.pathname.startsWith('/cover/')) file = path.join(coverDir(), path.basename(rest));
  else {
    const p = path.join(APP_DIR, path.normalize(decodeURIComponent(url.pathname)));
    file = p.startsWith(APP_DIR + path.sep) ? p : null;
  }
  if (!file) return new Response('No permitido', { status: 403 });
  let st;
  try { st = await fsp.stat(file); } catch { return new Response('No existe', { status: 404 }); }
  const headers = { 'Content-Type': MIME[path.extname(file).toLowerCase()] || 'application/octet-stream', 'Accept-Ranges': 'bytes' };
  // Peticiones parciales: imprescindible para poder avanzar dentro de una canción.
  const m = /bytes=(\d*)-(\d*)/.exec(request.headers.get('range') || '');
  let start = 0, end = st.size - 1, status = 200;
  if (m && (m[1] || m[2])) {
    if (m[1]) { start = Number(m[1]); if (m[2]) end = Math.min(end, Number(m[2])); }
    else start = Math.max(0, st.size - Number(m[2]));
    if (start > end) return new Response(null, { status: 416, headers: { 'Content-Range': `bytes */${st.size}` } });
    status = 206;
    headers['Content-Range'] = `bytes ${start}-${end}/${st.size}`;
  }
  headers['Content-Length'] = String(Math.max(0, end - start + 1));
  const body = st.size ? Readable.toWeb(fs.createReadStream(file, { start, end })) : null;
  return new Response(body, { status, headers });
}

function handleIpc() {
  const on = (name, fn) => ipcMain.handle(`ikm:${name}`, (e, ...args) => {
    if (!e.senderFrame?.url.startsWith('ikm://app/')) throw new Error('origen no permitido');
    return fn(...args);
  });
  on('getSources', () => sources());
  on('addSource', async () => {
    const r = await dialog.showOpenDialog(win, { title: 'Elige una carpeta o un USB', properties: ['openDirectory', 'multiSelections'] });
    if (r.canceled) return null;
    return r.filePaths.map(addFolder)[0];
  });
  on('addPaths', async (paths) => {
    let added = 0;
    const files = [];
    for (const p of paths) {
      const st = await fsp.stat(p).catch(() => null);
      if (st?.isDirectory()) { addFolder(p); added++; }
      else if (st && scanner.isAudio(p)) files.push(p);
    }
    return { added, tracks: files.length ? await scanner.scanFiles(files, { coverDir: coverDir(), toUrl, coverUrl }) : [] };
  });
  on('removeSource', (id) => { folders = folders.filter((f) => f.id !== id); saveConfig(); });
  on('scan', async (id, cached) => {
    const source = sources().find((s) => s.id === id);
    if (!source?.available) return [];
    scanner.folderArtCache.clear();
    const files = await scanner.walk(source.path);
    return scanner.scanFiles(files, {
      coverDir: coverDir(), toUrl, coverUrl,
      cached: new Map((cached || []).map((t) => [t.id, t])),
      onProgress: (p) => send('scan-progress', { sourceId: id, ...p }),
    });
  });
  on('readLyrics', (file) => (allowed.has(file) || inSources(file) ? scanner.readLyrics(file) : null));
  on('reveal', (file) => { if (allowed.has(file) || inSources(file)) shell.showItemInFolder(file); });
  on('takeOpenedFiles', async () => {
    const files = opened.splice(0);
    return files.length ? scanner.scanFiles(files, { coverDir: coverDir(), toUrl, coverUrl }) : [];
  });
  on('version', () => app.getVersion());
  on('checkUpdate', () => updater.check());
  on('installUpdate', () => updater.install());
  on('setTheme', (dark) => {
    nativeTheme.themeSource = dark ? 'dark' : 'light';
    win?.setBackgroundColor(dark ? '#0a0a11' : '#f4f4f9');
  });
}

const audioArgs = (argv) => argv.slice(1).filter((a) => !a.startsWith('-') && scanner.isAudio(a) && fs.existsSync(a)).map((a) => path.resolve(a));

async function openFiles(files) {
  if (!files.length) return;
  send('open-files', await scanner.scanFiles(files, { coverDir: coverDir(), toUrl, coverUrl }));
}

function createWindow() {
  win = new BrowserWindow({
    width: 1240, height: 800, minWidth: 380, minHeight: 560,
    backgroundColor: '#0a0a11', autoHideMenuBar: true, show: false,
    icon: path.join(APP_DIR, 'img', 'icon.png'),
    webPreferences: { preload: path.join(__dirname, 'preload.js'), contextIsolation: true, sandbox: true, backgroundThrottling: false },
  });
  win.removeMenu();
  win.once('ready-to-show', () => win.show());
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', (e) => e.preventDefault());
  win.loadURL('ikm://app/index.html');
  win.on('closed', () => { win = null; });
}

if (!app.requestSingleInstanceLock()) app.quit();
else {
  app.on('second-instance', (_e, argv) => {
    if (win) { if (win.isMinimized()) win.restore(); win.focus(); }
    openFiles(audioArgs(argv));
  });
  app.whenReady().then(async () => {
    app.setAppUserModelId('com.ikerstudio.musicplayer');
    loadConfig();
    opened = audioArgs(process.argv);
    updater = createUpdater((s) => send('update', s));
    protocol.handle('ikm', (request) => {
      const url = new URL(request.url);
      if (url.pathname.startsWith('/media/')) {
        const file = decodeURIComponent(url.pathname.slice(7));
        if (!allowed.has(file) && (scanner.isAudio(file) || /\.(jpe?g|png|webp)$/i.test(file)) && inSources(file)) allowed.add(file);
      }
      return serve(request);
    });
    handleIpc();
    createWindow();
    watchUsb((drives) => { usb = drives.map(usbSource); send('sources'); });
  });
  app.on('window-all-closed', () => app.quit());
}
