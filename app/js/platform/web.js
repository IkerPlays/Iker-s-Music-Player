// Modo navegador (para desarrollar sin Electron ni Android): elige una carpeta y suena.
import { createHtmlEngine } from './html-engine.js';

export function createWebPlatform() {
  const sources = [], files = new Map();
  const pick = () => new Promise((resolve) => {
    const input = Object.assign(document.createElement('input'), { type: 'file', multiple: true, webkitdirectory: true });
    input.onchange = () => resolve([...input.files]);
    input.click();
  });
  return {
    name: 'web',
    engine: createHtmlEngine(),
    getSources: async () => sources,
    async addSource() {
      const list = (await pick()).filter((f) => /\.(mp3|m4a|flac|wav|ogg|opus|aac)$/i.test(f.name));
      if (!list.length) return null;
      const source = { id: `web:${Date.now()}`, kind: 'folder', name: list[0].webkitRelativePath.split('/')[0] || 'Archivos', available: true };
      sources.push(source);
      files.set(source.id, list);
      return source;
    },
    removeSource: async (id) => { sources.splice(sources.findIndex((s) => s.id === id), 1); },
    scan: async (source) => (files.get(source.id) || []).map((f) => ({
      id: `${source.id}/${f.name}`, title: f.name.replace(/\.[^.]+$/, ''), url: URL.createObjectURL(f), folder: source.name, mtime: f.lastModified,
    })),
    onSources: () => {},
    artwork: async () => null,
    readLyrics: async () => null,
    updater: null,
  };
}
