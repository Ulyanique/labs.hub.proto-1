/**
 * Индекс пакета. Единственная точка входа: агент и лаборатория подключают
 * `labs-rng` и получают всё, не зная структуры файлов.
 *
 * Код в mulberry32.ts взят из archon.game.proto-3/src/game/noise.ts без
 * изменений: это работающая реализация, а не новая. Задача пакета —
 * сделать её общей, а не переписать.
 */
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
