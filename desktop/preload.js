const { contextBridge, ipcRenderer, webUtils } = require('electron');

const call = (name) => (...args) => ipcRenderer.invoke(`ikm:${name}`, ...args);

contextBridge.exposeInMainWorld('ikerNative', {
  getSources: call('getSources'),
  addSource: call('addSource'),
  addPaths: call('addPaths'),
  removeSource: call('removeSource'),
  takeOpenedFiles: call('takeOpenedFiles'),
  readLyrics: call('readLyrics'),
  reveal: call('reveal'),
  version: call('version'),
  checkUpdate: call('checkUpdate'),
  installUpdate: call('installUpdate'),
  setTheme: call('setTheme'),
  pathFor: (file) => webUtils.getPathForFile(file),
  async scan(sourceId, cached, onProgress) {
    const listener = (_e, p) => { if (p.sourceId === sourceId) onProgress?.(p); };
    ipcRenderer.on('ikm:scan-progress', listener);
    try { return await ipcRenderer.invoke('ikm:scan', sourceId, cached); }
    finally { ipcRenderer.removeListener('ikm:scan-progress', listener); }
  },
  on(channel, fn) {
    if (['sources', 'update', 'open-files'].includes(channel)) ipcRenderer.on(`ikm:${channel}`, (_e, data) => fn(data));
  },
});
