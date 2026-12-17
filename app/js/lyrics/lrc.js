// Parser y utilidades del formato LRC (letras sincronizadas).

const TIME = /\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]/g;
const WORD_TIME = /<\d{1,3}:\d{1,2}(?:[.:]\d{1,3})?>/g;

export function parseLrc(text) {
  const lines = [];
  let offset = 0;
  for (const raw of String(text || '').split(/\r?\n/)) {
    const off = raw.match(/^\s*\[offset:\s*([+-]?\d+)\s*\]/i);
    if (off) { offset = Number(off[1]) / 1000; continue; }
    const times = [];
    TIME.lastIndex = 0;
    let m, end = 0;
    const s = raw.trimStart();
    while ((m = TIME.exec(s)) && m.index === end) {
      const frac = m[3] ? Number(`0.${m[3]}`) : 0;
      times.push(Number(m[1]) * 60 + Number(m[2]) + frac);
      end = TIME.lastIndex;
    }
    if (!times.length) continue;
    const content = s.slice(end).replace(WORD_TIME, '').trim();
    for (const t of times) lines.push({ t, text: content });
  }
  // En LRC, offset positivo = la letra aparece antes.
  for (const l of lines) l.t = Math.max(0, l.t - offset);
  return lines.sort((a, b) => a.t - b.t);
}

export const isSynced = (text) => /^\s*\[\d{1,3}:\d{1,2}/m.test(String(text || ''));

/** Índice de la línea activa en el segundo `t` (-1 antes de la primera). */
export function activeIndex(lines, t) {
  let lo = 0, hi = lines.length - 1, res = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].t <= t) { res = mid; lo = mid + 1; } else hi = mid - 1;
  }
  return res;
}
