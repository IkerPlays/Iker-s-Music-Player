import { createHtmlEngine } from './html-engine.js';

export function createDesktopPlatform(api) {
  return {
    name: 'desktop',
    engine: createHtmlEngine(),
    getSources: () => api.getSources(),
    addSource: () => api.addSource(),
    addPaths: (files) => api.addPaths([...files].map((f) => api.pathFor(f)).filter(Boolean)),
    removeSource: (id) => api.removeSource(id),
    scan: (source, cached, onProgress) => api.scan(source.id, cached, onProgress),
    onSources: (fn) => api.on('sources', fn),
    onOpenFiles: (fn) => { api.on('open-files', fn); api.takeOpenedFiles().then((t) => t.length && fn(t)); },
    artwork: async (t) => t.art || null,
    readLyrics: (t) => api.readLyrics(t.path),
    reveal: (t) => api.reveal(t.path),
    updater: {
      version: () => api.version(),
      check: () => api.checkUpdate(),
      install: () => api.installUpdate(),
      on: (fn) => api.on('update', fn),
    },
    setTheme: (dark) => api.setTheme(dark),
  };
}
