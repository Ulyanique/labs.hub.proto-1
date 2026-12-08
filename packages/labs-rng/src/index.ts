/**
 * Индекс пакета. Единственная точка входа: агент и лаборатория подключают
 * `labs-rng` и получают всё, не зная структуры файлов.
 *
 * Алгоритм Mulberry32 и пространственный шум происходят из archon.game.proto-3.
 * Объектный API createRng расширяет идеи organ.lab.proto-2/src/core/random.ts:
 * он оборачивает один канонический генератор, а не добавляет вторую реализацию.
 */
export { createRng, type Rng } from './create-rng.ts';
export {
  hash2,
  hashInt,
  mulberry32,
  lerp,
  clamp,
  smoothstep,
  noise2,
  fbm,
  pick
} from './mulberry32.ts';
