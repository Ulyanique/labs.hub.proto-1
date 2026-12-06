// Тесты держат единственное обещание пакета: один сид — одна
// последовательность. Всё остальное вторично: если это не так, пакет
// бесполезен, потому что именно на детерминизм заявлен P-0004.
import test from 'node:test';
import assert from 'node:assert/strict';
import { mulberry32, hash2, hashInt, noise2, fbm, pick, clamp, lerp, smoothstep } from '../src/index.ts';

test('mulberry32: одинаковый сид даёт одинаковую последовательность', () => {
  const a = mulberry32(42);
  const b = mulberry32(42);
  for (let i = 0; i < 100; i++) {
    assert.equal(a(), b(), `разошлись на шаге ${i}`);
  }
});

test('mulberry32: разные сиды дают разные последовательности', () => {
  const a = mulberry32(1);
  const b = mulberry32(2);
  const av = Array.from({ length: 20 }, a);
  const bv = Array.from({ length: 20 }, b);
  assert.notDeepEqual(av, bv);
});

test('mulberry32: значения в [0, 1)', () => {
  const r = mulberry32(7);
  for (let i = 0; i < 1000; i++) {
    const v = r();
    assert.ok(v >= 0 && v < 1, `вне диапазона: ${v}`);
  }
});

test('mulberry32: сид 0 не вырождается в константу', () => {
  // Частая ошибка — нулевой сид даёт одну и ту же последовательность.
  const r = mulberry32(0);
  const vals = new Set(Array.from({ length: 10 }, r));
  assert.ok(vals.size > 5, `вырожденная последовательность: ${[...vals].join(', ')}`);
});

test('hash2: детерминирован по координатам и сиду', () => {
  assert.equal(hash2(3, 4), hash2(3, 4));
  assert.equal(hash2(3, 4, 9), hash2(3, 4, 9));
  assert.notEqual(hash2(3, 4, 1), hash2(3, 4, 2));
  assert.notEqual(hash2(3, 4), hash2(4, 3));
});

test('hash2 и hashInt: в допустимых диапазонах', () => {
  for (let x = -50; x < 50; x += 7) {
    const h = hash2(x, -x, 3);
    assert.ok(h >= 0 && h < 1, `hash2 вне [0,1): ${h}`);
    const hi = hashInt(x, -x, 3);
    assert.ok(Number.isInteger(hi), `hashInt не целое: ${hi}`);
  }
});

test('noise2 и fbm: воспроизводимы и в диапазоне', () => {
  // noise2 возвращает [-1, 1] — классическая реализация шума со знаком.
  // Ожидать [0,1] было моей ошибкой, а не ошибкой пакета.
  for (let i = 0; i < 20; i++) {
    const x = i * 0.37;
    const y = -i * 0.21;
    assert.equal(noise2(x, y), noise2(x, y), `noise2 нестабилен на ${x},${y}`);
    const n = noise2(x, y);
    assert.ok(n >= -1 && n <= 1, `noise2 вне [-1,1]: ${n}`);
  }
  assert.equal(fbm(1.5, 2.5), fbm(1.5, 2.5));
  const f = fbm(1.5, 2.5);
  assert.ok(Number.isFinite(f), `fbm не число: ${f}`);
});

test('pick: детерминирован и берёт из массива', () => {
  // Сигнатура pick(rng, arr): генератор первым аргументом.
  const arr = ['a', 'b', 'c', 'd'];
  const first = pick(mulberry32(11), arr);
  const again = pick(mulberry32(11), arr);
  assert.equal(first, again, 'pick недетерминирован');
  assert.ok(arr.includes(first), 'pick вернул не из массива');
  // Один и тот же генератор на разных шагах даёт разные значения.
  const r = mulberry32(3);
  const seen = new Set([pick(r, arr), pick(r, arr), pick(r, arr)]);
  assert.ok(seen.size > 1, 'pick всегда возвращает одно и то же');
});

test('clamp, lerp, smoothstep: границы и края', () => {
  assert.equal(clamp(5, 0, 1), 1);
  assert.equal(clamp(-5, 0, 1), 0);
  assert.equal(clamp(0.5, 0, 1), 0.5);
  assert.equal(lerp(0, 10, 0), 0);
  assert.equal(lerp(0, 10, 1), 10);
  assert.equal(lerp(0, 10, 0.5), 5);
  assert.equal(smoothstep(0, 1, 0), 0);
  assert.equal(smoothstep(0, 1, 1), 1);
  // smoothstep должен быть монотонным, а не просто линейным.
  assert.ok(smoothstep(0, 1, 0.5) === 0.5);
  assert.ok(smoothstep(0, 1, 0.25) < 0.25);
});

test('снимок: последовательность сида 42 не менялась', () => {
  // Защита от случайного изменения алгоритма: лаборатории, скопировавшие
  // пакет, получат другой мир, если числа поменяются.
  const r = mulberry32(42);
  const got = Array.from({ length: 5 }, () => Number(r().toFixed(10)));
  // Числа сняты с работающей реализации, а не написаны вручную:
  // это эталон, с которым сверяются копии в лабораториях.
  assert.deepEqual(got, [
    0.6011037519,
    0.448290559,
    0.8524657935,
    0.6697340414,
    0.1748138987
  ]);
});
