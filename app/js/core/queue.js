// Lógica pura de la cola de reproducción (sin DOM, con tests en /test).
// q = { list: [id], index: n, shuffle: bool, original: [id] }

function shuffled(arr, rnd) {
  const a = arr.slice();
  for (let i = a.length - 1; i > 0; i--) {
    const j = Math.floor(rnd() * (i + 1));
    [a[i], a[j]] = [a[j], a[i]];
  }
  return a;
}

export function createQueue(ids, start = 0, shuffle = false, rnd = Math.random) {
  const q = { original: ids.slice(), list: ids.slice(), index: ids.length ? Math.max(0, Math.min(start, ids.length - 1)) : -1, shuffle: false };
  return shuffle ? setShuffle(q, true, rnd) : q;
}

export function setShuffle(q, on, rnd = Math.random) {
  if (!q.list.length) return { ...q, shuffle: on };
  const current = q.list[q.index];
  if (on) {
    const rest = q.list.filter((_, i) => i !== q.index);
    return { ...q, list: [current, ...shuffled(rest, rnd)], index: 0, shuffle: true };
  }
  const list = q.original.slice();
  return { ...q, list, index: Math.max(0, list.indexOf(current)), shuffle: false };
}

export function playNext(q, ids) {
  if (!q.list.length) return createQueue(ids, 0);
  const list = q.list.slice();
  list.splice(q.index + 1, 0, ...ids);
  const original = q.original.slice();
  original.splice(original.indexOf(q.list[q.index]) + 1, 0, ...ids);
  return { ...q, list, original };
}

export function append(q, ids) {
  if (!q.list.length) return createQueue(ids, 0);
  return { ...q, list: [...q.list, ...ids], original: [...q.original, ...ids] };
}

export function removeAt(q, pos) {
  if (pos < 0 || pos >= q.list.length) return q;
  const list = q.list.slice();
  const [id] = list.splice(pos, 1);
  const original = q.original.slice();
  const o = original.indexOf(id);
  if (o >= 0) original.splice(o, 1);
  let index = q.index;
  if (pos < index) index--;
  if (index >= list.length) index = list.length - 1;
  return { ...q, list, original, index };
}

export function move(q, from, to) {
  if (from === to || from < 0 || to < 0 || from >= q.list.length || to >= q.list.length) return q;
  const list = q.list.slice();
  const [x] = list.splice(from, 1);
  list.splice(to, 0, x);
  let index = q.index;
  if (from === index) index = to;
  else if (from < index && to >= index) index--;
  else if (from > index && to <= index) index++;
  return { ...q, list, index, original: q.shuffle ? q.original : list.slice() };
}

/** Quita ids que ya no existen (p. ej. al desconectar un USB). */
export function removeIds(q, gone) {
  const list = [], original = q.original.filter((id) => !gone.has(id));
  let index = -1, currentGone = false;
  q.list.forEach((id, i) => {
    if (i === q.index) {
      currentGone = gone.has(id);
      index = list.length;
    }
    if (!gone.has(id)) list.push(id);
  });
  index = list.length ? Math.max(0, Math.min(index, list.length - 1)) : -1;
  return { queue: { ...q, list, original, index }, currentGone };
}
