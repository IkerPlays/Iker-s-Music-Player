// Almacenamiento local (IndexedDB): biblioteca cacheada, letras, listas y ajustes.
let dbPromise;

function open() {
  dbPromise ||= new Promise((resolve, reject) => {
    const req = indexedDB.open('ikers-music', 1);
    req.onupgradeneeded = () => {
      for (const name of ['tracks', 'lyrics', 'kv']) req.result.createObjectStore(name);
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  return dbPromise;
}

async function tx(store, mode, fn) {
  const db = await open();
  return new Promise((resolve, reject) => {
    const t = db.transaction(store, mode);
    const out = fn(t.objectStore(store));
    t.oncomplete = () => resolve(out?.result);
    t.onerror = () => reject(t.error);
    t.onabort = () => reject(t.error);
  });
}

export const dbGet = (store, key) => tx(store, 'readonly', (s) => s.get(key));
export const dbSet = (store, key, val) => tx(store, 'readwrite', (s) => s.put(val, key));
export const dbDel = (store, key) => tx(store, 'readwrite', (s) => s.delete(key));
export const dbClear = (store) => tx(store, 'readwrite', (s) => s.clear());
export const dbKeys = (store) => tx(store, 'readonly', (s) => s.getAllKeys());
