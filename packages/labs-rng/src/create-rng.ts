import { mulberry32 } from './mulberry32.ts';

/**
 * Seeded random source with the common operations used by LABS generators.
 * The sequence is owned by `next`; helpers consume it in call order.
 */
export interface Rng {
  /** Next uniform float in `[0, 1)`. */
  next(): number;
  /** Uniform float in `[min, max)`; equal bounds return that bound. */
  range(min: number, max: number): number;
  /** Uniform integer in `[min, max]` (inclusive). */
  int(min: number, max: number): number;
  /** Uniform element of a non-empty list. */
  pick<T>(items: readonly T[]): T;
  /** Weighted choice; weights must be finite, non-negative, and not all zero. */
  weighted<T>(items: readonly (readonly [value: T, weight: number])[]): T;
}

/**
 * Build a reproducible helper API over the package's canonical Mulberry32
 * stream. The public seed contract follows P-0004: an integer from 0 to 9999.
 * This object facade is additive: `mulberry32(seed): () => number` remains
 * available with its original behavior for existing callers.
 */
export function createRng(seed: number): Rng {
  if (!Number.isInteger(seed) || seed < 0 || seed > 9999) {
    throw new RangeError('createRng() expects an integer seed in [0, 9999] (P-0004)');
  }

  const next = mulberry32(seed);

  return {
    next,

    range(min, max) {
      if (!Number.isFinite(min) || !Number.isFinite(max) || max < min || !Number.isFinite(max - min)) {
        throw new RangeError('range() expects finite bounds with a finite span and max >= min');
      }
      return min + next() * (max - min);
    },

    int(min, max) {
      if (!Number.isSafeInteger(min) || !Number.isSafeInteger(max) || max < min) {
        throw new RangeError('int() expects safe integer bounds with max >= min');
      }
      const span = max - min + 1;
      if (!Number.isSafeInteger(span)) {
        throw new RangeError('int() range is too large to represent safely');
      }
      return min + Math.floor(next() * span);
    },

    pick<T>(items: readonly T[]): T {
      if (items.length === 0) throw new RangeError('pick() called with an empty array');
      return items[Math.floor(next() * items.length)]!;
    },

    weighted<T>(items: readonly (readonly [value: T, weight: number])[]): T {
      if (items.length === 0) throw new RangeError('weighted() called with an empty array');

      let total = 0;
      let lastPositive = -1;
      for (let i = 0; i < items.length; i++) {
        const weight = items[i]![1];
        if (!Number.isFinite(weight) || weight < 0) {
          throw new RangeError('weighted() weights must be finite and non-negative');
        }
        if (weight > 0) {
          total += weight;
          lastPositive = i;
        }
      }
      if (!(total > 0) || !Number.isFinite(total)) {
        throw new RangeError('weighted() needs a finite positive total weight');
      }

      let threshold = next() * total;
      for (let i = 0; i < items.length; i++) {
        const [value, weight] = items[i]!;
        if (weight === 0) continue;
        threshold -= weight;
        if (threshold <= 0) return value;
      }

      // Floating-point safety net: choose the final positive-weight item.
      return items[lastPositive]![0];
    },
  };
}
