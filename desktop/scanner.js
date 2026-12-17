// Escaneo de carpetas y lectura de etiquetas (music-metadata).
const fs = require('node:fs/promises');
const path = require('node:path');
const crypto = require('node:crypto');

const AUDIO = new Set(['.mp3', '.m4a', '.aac', '.flac', '.wav', '.ogg', '.oga', '.opus', '.webm', '.m4b']);
const SKIP = new Set(['$recycle.bin', 'system volume information', 'node_modules', '.git', '.trash', '.trashes', 'android', 'windows', '$windows.~bt']);

const isAudio = (file) => AUDIO.has(path.extname(file).toLowerCase());
const sha = (s) => crypto.createHash('sha1').update(s).digest('hex');

async function walk(dir, out = [], depth = 0) {
  if (depth > 12 || out.length >= 30000) return out;
  let entries;
  try { entries = await fs.readdir(dir, { withFileTypes: true }); } catch { return out; }
  for (const e of entries) {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) {
      if (!e.name.startsWith('.') && !SKIP.has(e.name.toLowerCase())) await walk(full, out, depth + 1);
    } else if (e.isFile() && !e.name.startsWith('._') && isAudio(e.name)) out.push(full);
  }
  return out;
}

let mm;
async function readTrack(file, coverDir, toUrl, cached) {
  const st = await fs.stat(file);
  const mtime = Math.round(st.mtimeMs);
  if (cached && cached.mtime === mtime && cached.size === st.size) {
    return { ...cached, url: toUrl(file) };
  }
  const track = {
    id: `file:${file}`, path: file, url: toUrl(file), folder: path.dirname(file), mtime, size: st.size,
    title: path.basename(file, path.extname(file)), artist: '', album: '', duration: 0, art: null,
  };
  try {
    mm ||= await import('music-metadata');
    const { common, format } = await mm.parseFile(file, { duration: true });
    Object.assign(track, {
      title: common.title || track.title,
      artist: common.artist || '',
      album: common.album || '',
      albumArtist: common.albumartist || '',
      trackNo: common.track?.no || 0,
      year: common.year || 0,
      genre: common.genre?.[0] || '',
      duration: format.duration || 0,
    });
    const pic = common.picture?.[0];
    if (pic) {
      const data = Buffer.from(pic.data);
      const name = `${sha(data)}.${/png/i.test(pic.format) ? 'png' : /webp/i.test(pic.format) ? 'webp' : 'jpg'}`;
      const dest = path.join(coverDir, name);
      await fs.writeFile(dest, data, { flag: 'wx' }).catch(() => {});
      track.cover = name;
    }
  } catch { /* archivo sin etiquetas o dañado: se muestra con el nombre */ }
  return track;
}

async function scanFiles(files, { coverDir, toUrl, coverUrl, cached = new Map(), onProgress }) {
  await fs.mkdir(coverDir, { recursive: true });
  const tracks = new Array(files.length);
  let next = 0, done = 0;
  async function worker() {
    while (next < files.length) {
      const i = next++;
      try {
        const t = await readTrack(files[i], coverDir, toUrl, cached.get(`file:${files[i]}`));
        t.art = t.cover ? coverUrl(t.cover) : (await folderArt(t.folder, toUrl));
        tracks[i] = t;
      } catch { /* desapareció mientras se escaneaba */ }
      if (++done % 20 === 0 || done === files.length) onProgress?.({ done, total: files.length });
    }
  }
  await Promise.all(Array.from({ length: 8 }, worker));
  return tracks.filter(Boolean);
}

const folderArtCache = new Map();
async function folderArt(dir, toUrl) {
  if (!folderArtCache.has(dir)) {
    folderArtCache.set(dir, (async () => {
      const names = await fs.readdir(dir).catch(() => []);
      return names.find((n) => /^(cover|folder|front|album|portada)\.(jpe?g|png|webp)$/i.test(n)) || null;
    })());
  }
  const name = await folderArtCache.get(dir);
  return name ? toUrl(path.join(dir, name)) : null;
}

/** Letra junto al archivo (.lrc / .txt) o incrustada en las etiquetas. */
async function readLyrics(file) {
  const base = file.slice(0, -path.extname(file).length);
  for (const ext of ['.lrc', '.LRC', '.txt']) {
    try {
      const text = await fs.readFile(base + ext, 'utf8');
      if (text.trim()) return text.replace(/^\uFEFF/, '');
    } catch { /* no existe */ }
  }
  try {
    mm ||= await import('music-metadata');
    const { common } = await mm.parseFile(file, { skipCovers: true });
    const l = common.lyrics?.[0];
    if (!l) return null;
    if (typeof l === 'string') return l;
    if (l.syncText?.length && l.syncText.every((s) => Number.isFinite(s.timestamp))) {
      return l.syncText.map((s) => {
        const t = s.timestamp / 1000;
        return `[${String(Math.floor(t / 60)).padStart(2, '0')}:${(t % 60).toFixed(2).padStart(5, '0')}]${s.text.trim()}`;
      }).join('\n');
    }
    return l.text || null;
  } catch { return null; }
}

module.exports = { walk, scanFiles, readLyrics, isAudio, folderArtCache };
