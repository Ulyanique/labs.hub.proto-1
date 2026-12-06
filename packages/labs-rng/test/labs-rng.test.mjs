// Тесты держат единственное обещание пакета: один сид — одна
// последовательность. Всё остальное вторично: если это не так, пакет
// бесполезен, потому что именно на детерминизм заявлен P-0004.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createRng, mulberry32, hash2, hashInt, noise2, fbm, pick, clamp, lerp, smoothstep } from '../src/index.ts';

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

// --- API improvements promoted from organ.lab.proto-2 -----------------------

test('createRng: объектный API использует тот же поток, что mulberry32', () => {
  const legacy = mulberry32(42);
  const object = createRng(42);
  for (let i = 0; i < 100; i++) assert.equal(object.next(), legacy(), `расхождение на шаге ${i}`);
});

test('createRng: seed соответствует P-0004 (целое от 0 до 9999)', () => {
  assert.equal(Number.isFinite(createRng(0).next()), true);
  assert.equal(Number.isFinite(createRng(9999).next()), true);
  for (const seed of [-1, 10000, 1.5, Number.NaN, Number.POSITIVE_INFINITY]) {
    assert.throws(() => createRng(seed), RangeError, `принят недопустимый seed ${seed}`);
  }
});

test('createRng: range — воспроизводимый [min, max)', () => {
  const a = createRng(19);
  const b = createRng(19);
  for (let i = 0; i < 100; i++) {
    const value = a.range(-3, 8);
    assert.ok(value >= -3 && value < 8);
    assert.equal(value, b.range(-3, 8));
  }
  assert.equal(createRng(1).range(5, 5), 5);
  assert.throws(() => createRng(1).range(2, 1), RangeError);
  assert.throws(() => createRng(1).range(-Number.MAX_VALUE, Number.MAX_VALUE), RangeError);
});

test('createRng: int включает обе границы и отвергает некорректный диапазон', () => {
  const rng = createRng(3);
  const seen = new Set(Array.from({ length: 500 }, () => rng.int(1, 3)));
  assert.deepEqual([...seen].sort(), [1, 2, 3]);
  assert.throws(() => createRng(1).int(2, 1), RangeError);
  assert.throws(() => createRng(1).int(0.5, 3), RangeError);
});

test('createRng: pick и weighted возвращают только допустимые значения', () => {
  const rng = createRng(9);
  assert.ok(['a', 'b', 'c'].includes(rng.pick(['a', 'b', 'c'])));
  for (let i = 0; i < 100; i++) {
    assert.equal(rng.weighted([['only', 1], ['never', 0]]), 'only');
  }
  assert.throws(() => rng.pick([]), RangeError);
  assert.throws(() => rng.weighted([]), RangeError);
  assert.throws(() => rng.weighted([['zero', 0]]), RangeError);
  assert.throws(() => rng.weighted([['negative', -1]]), RangeError);
  assert.throws(() => rng.weighted([['infinite', Infinity]]), RangeError);
});

test('createRng: golden-последовательность прежнего API не меняется', () => {
  const legacy = mulberry32(42);
  const object = createRng(42);
  for (let i = 0; i < 5; i++) assert.equal(object.next(), legacy());
  const fromSeed = createRng(42);
  const got = Array.from({ length: 5 }, () => Number(fromSeed.next().toFixed(10)));
  assert.deepEqual(got, [0.6011037519, 0.448290559, 0.8524657935, 0.6697340414, 0.1748138987]);
});

test('createRng: golden-векторы P-0004 сохранены на границах диапазона seed', () => {
  const fixtures = [
    [0, [0.2664292087, 0.0003297457, 0.2232720274, 0.1462021479, 0.4673278229]],
    [9999, [0.1706179297, 0.8889230492, 0.8264535402, 0.4911882891, 0.0964722037]],
  ];

  for (const [seed, expected] of fixtures) {
    const rng = createRng(seed);
    const got = Array.from({ length: 5 }, () => Number(rng.next().toFixed(10)));
    assert.deepEqual(got, expected, `golden-вектор изменился для seed ${seed}`);
  }
});
