import test from 'node:test';
import assert from 'node:assert/strict';
import * as Q from '../app/js/core/queue.js';
import { parseLrc, activeIndex, isSynced } from '../app/js/lyrics/lrc.js';
import { guessMeta, score, findLyrics } from '../app/js/lyrics/provider.js';
import { fmtTime, isNewer } from '../app/js/core/util.js';

test('cola: aleatorio conserva la canción actual y se puede deshacer', () => {
  const q = Q.createQueue(['a', 'b', 'c', 'd'], 2);
  const s = Q.setShuffle(q, true, () => 0.3);
  assert.equal(s.list[0], 'c');
  assert.deepEqual([...s.list].sort(), ['a', 'b', 'c', 'd']);
  const back = Q.setShuffle(s, false);
  assert.deepEqual(back.list, ['a', 'b', 'c', 'd']);
  assert.equal(back.index, 2);
});

test('cola: insertar, mover y quitar mantienen la canción actual', () => {
  let q = Q.createQueue(['a', 'b', 'c'], 1);
  q = Q.playNext(q, ['x']);
  assert.deepEqual(q.list, ['a', 'b', 'x', 'c']);
  q = Q.move(q, 3, 0);
  assert.equal(q.list[q.index], 'b');
  q = Q.removeAt(q, 0);
  assert.equal(q.list[q.index], 'b');
});

test('cola: al quitar el USB salta a la siguiente disponible', () => {
  const { queue, currentGone } = Q.removeIds(Q.createQueue(['a', 'usb1', 'usb2', 'b'], 1), new Set(['usb1', 'usb2']));
  assert.ok(currentGone);
  assert.equal(queue.list[queue.index], 'b');
});

test('LRC: varias marcas, desfase y línea activa', () => {
  const lines = parseLrc('[ar:x]\n[offset:+500]\n[00:10.50][00:20.00]Hola\n[00:15]Adiós');
  assert.deepEqual(lines.map((l) => [l.t, l.text]), [[10, 'Hola'], [14.5, 'Adiós'], [19.5, 'Hola']]);
  assert.equal(activeIndex(lines, 9), -1);
  assert.equal(activeIndex(lines, 15), 1);
  assert.ok(isSynced('[00:01.00]a'));
  assert.ok(!isSynced('[Coro]\na'));
});

test('letras: deduce artista y título desde el nombre del archivo', () => {
  assert.deepEqual(guessMeta({ title: '03. Luna Vega - Lluvia (Official Video)', artist: 'Artista desconocido', duration: 200.4 }),
    { title: 'Lluvia', artist: 'Luna Vega', album: '', duration: 200 });
});

test('letras: descarta canciones distintas', () => {
  const meta = { title: 'Lluvia', artist: 'Luna Vega', duration: 200 };
  assert.equal(score(meta, { trackName: 'Sol', artistName: 'Luna Vega', duration: 200 }), -1);
  assert.equal(score(meta, { trackName: 'Lluvia', artistName: 'Otro Grupo', duration: 200 }), -1);
  assert.ok(score(meta, { trackName: 'Lluvia', artistName: 'Luna Vega', duration: 201, syncedLyrics: 'x' }) > 8);
});

const reply = (body, status = 200) => ({ ok: status < 300, status, json: async () => body });

test('letras: usa la coincidencia exacta y, si no existe, busca', async () => {
  const fake = async (url) => (url.includes('/get?') ? reply({}, 404)
    : reply([{ trackName: 'Lluvia', artistName: 'Luna Vega', duration: 200, syncedLyrics: '[00:01.00]gotas' }]));
  const r = await findLyrics({ title: 'Lluvia', artist: 'Luna Vega', duration: 200 }, fake);
  assert.equal(r.synced, '[00:01.00]gotas');
});

test('letras: no sincroniza con una versión de otra duración', async () => {
  const fake = async (url) => (url.includes('/get?') ? reply({}, 404)
    : reply([{ trackName: 'Lluvia', artistName: 'Luna Vega', duration: 320, syncedLyrics: '[00:01.00]gotas' }]));
  const r = await findLyrics({ title: 'Lluvia', artist: 'Luna Vega', duration: 200 }, fake);
  assert.equal(r.synced, null);
  assert.equal(r.plain, 'gotas');
});

test('versiones y tiempos', () => {
  assert.ok(isNewer('v1.0.12', '1.0.9'));
  assert.ok(!isNewer('v1.0.0', '1.0.0'));
  assert.equal(fmtTime(3725), '1:02:05');
});
