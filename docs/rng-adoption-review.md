# Пилот внедрения `labs-rng`: read-only проверка mat

**Срез:** read-only проверка закреплённых refs ниже; это выбор кандидата и
план, не изменение лаборатории. Внешний репозиторий и открытый PR не менялись.

## Почему проверена mat

У `mat.lab.proto-2` есть заявленная потребность в `labs-rng`, а в открытом PR
уже появился каталог с таким именем. Это делает mat самым конкретным кандидатом
на пилот из текущих заявок — но пока **не подтверждённым потребителем**.

Проверены две точки:

| Точка | Ref | Результат |
|---|---|---|
| `main` | `47432a8eabd7fa13eed5e10756c46bbb124c8068` | `packages/labs-rng` отсутствует |
| PR #1, `arena/0a4cc008-mat-lab-proto-2` | head `14dc008a13e42d8e73e097ced876bb6fcd499ee6` | есть копия кода в `packages/labs-rng`, PR открыт и не считается принятым |

## Что фактически содержит PR #1

- `packages/labs-rng/src/rng.ts`, README и тест, но **нет собственного
  `packages/labs-rng/package.json`** и версии копии.
- Основной код материалов по-прежнему определяет `mulberry32` в
  `src/lib/procmat/variation.ts`; `src/lib/procmat/fx.ts` импортирует его из
  локального `./variation`.
- Поиск импортов по `src/` и `packages/` не нашёл использования
  `packages/labs-rng/src/rng.ts`. В `packages/labs-template/src/rng.ts` есть
  ещё одна копия генератора.
- Значит, появление папки в открытой ветке — это **предложенная поставка**, а не
  доказанное подключение канонического пакета к приложению.
- Тест `mulberry32 детерминирован` в копии вызывает `mulberry32(42)()` заново
  для каждого элемента массива: он сравнивает повтор первого значения, а не
  пять последовательных значений потока. Независимые golden-векторы хаба для
  seed `0`, `42` и `9999` проверяют последовательность лучше.

`catalog/for-agents.json` может показывать `verified: true` для `mat`, потому
что пакет найден в хабе. Это означает, что источник доступен в хабе; само по
себе это **не** доказывает, что mat установила или использует его. Для факта
adoption надо проверять основной код, manifest/workspace и согласованную версию.

## Совместимость и границы переноса

Функциональная форма `mulberry32(seed): () => number` у mat подходит к legacy
экспорту `mulberry32` из `labs-rng`; можно заменить источник генератора без
переписывания функций вариации. Объектный `createRng` — другой API и не является
drop-in заменой локального типа `Rng = () => number`.

Не следует переносить вместе с ядром всё содержимое копии:

- `tri` и `gauss` нужно считать отдельными capability; включать их в общий
  пакет стоит только при наличии общего контракта и тестов;
- `randomSeed()` в копии и `randomRng()` в `variation.ts` используют
  `Math.random()`, что расходится с H-4/P-0004. Не подключать это как часть
  детерминированного API; отдельно согласовать источник начального seed.
- Сохранить локальную семантику параметров материалов и тесты graph variation;
  замена источника случайных чисел не должна менять golden-результаты.

## Предложение для пилота

Только после подтверждения владельца mat:

1. Взять `mulberry32` из канонического `labs-rng` v0.2.0 (или из версии, которую
   владелец согласует), а не поддерживать вторую реализацию в
   `src/lib/procmat/variation.ts`.
2. Оставить `tri` и материальную вариацию локальными на первом шаге; не менять
   интерфейсы `varyGraph`, `rerollSeeds` и `randomizeGraph`.
3. Удалить или явно пометить неиспользуемую копию в `packages/labs-rng`; если
   применяется vendored copy, записать версию, исходный commit и проверяемый
   provenance рядом с кодом.
4. Добавить тесты потребителя: импорт действительно идёт из выбранного общего
   источника, последовательности для `0/42/9999` совпадают с golden-векторами,
   а существующие graph/material regression tests проходят.
5. Отдельно решить судьбу `Math.random()` в `randomRng`/`randomSeed`; не считать
   его детерминированным или частью `labs-rng`.

## Patch proposal (не применён к внешнему PR)

Собран applyable diff:
[`docs/proposals/mat-labs-rng-v0.2.0.patch`](proposals/mat-labs-rng-v0.2.0.patch).
Он адресован актуальному PR #1 head
`14dc008a13e42d8e73e097ced876bb6fcd499ee6` и меняет 11 файлов. Между прежним
снимком `0d8462f9811311ec41b0496dc52af67930f7985c` и этим head RNG-файлы не
менялись; `git apply --check` прошёл на свежем снимке нового head. Затем patch
применён только в одноразовую копию для проверки. Там `npm run verify` прошёл:
typecheck, lint, 132/132 теста и обе production-сборки. Внешний PR, его ветка и
`standards/` не менялись.

Vendored source зафиксирован как `packages/labs-rng` v0.2.0 из
`Ulyanique/labs.hub.proto-1@1ece4f3b9ef0a4e91a4c09a8ee1a49d57f895733`;
ядро RNG копируется verbatim. `package.json` и Vitest-тест адаптированы для mat,
`UPSTREAM.md` фиксирует это. Патч сохраняет mat-local `tri`, `gauss`,
`randomSeed` (последний помечен deprecated и остаётся вне canonical entry
point), а также readonly-compatible `pick`. Не переносить `Math.random()` в
детерминированный API.

В `src/lib/procmat/variation.ts` заменить только реализацию генератора, сохранив
функциональный тип и экспорт для существующих импортёров из `procmat/index.ts`:

```diff
 import * as THREE from "three";
 import { cloneGraph } from "./graph";
 import { getDef } from "./nodes";
 import type { MaterialGraph, ParamDef, ParamValue, RampStop, SocketDef, Variant } from "./types";
+import { mulberry32 } from "../../../packages/labs-rng/src/index.ts";

 export type Rng = () => number;
-
-export function mulberry32(seed: number): Rng {
-  let a = seed >>> 0;
-  return () => {
-    a = (a + 0x6d2b79f5) >>> 0;
-    let t = a;
-    t = Math.imul(t ^ (t >>> 15), t | 1);
-    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
-    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
-  };
-}
+export { mulberry32 };
 export const randomRng = (): Rng => mulberry32((Math.random() * 2 ** 32) >>> 0);
```

`tsconfig.json` уже включает `packages/`, использует bundler resolution и
`allowImportingTsExtensions`, поэтому этот относительный import соответствует
настройкам PR #1. `src/lib/procmat/index.ts` экспортирует `mulberry32` из
`variation.ts` и менять его не требуется.

Заменить vacuous тест в `packages/labs-rng/rng.test.ts` на последовательные
чтения одного генератора и фиксированные векторы `0/42/9999`; в
`src/lib/procmat/variation.test.ts` проверить golden-последовательность через
production export. В `packages/README.md` описать API хабной версии; не выдавать
mat-специфичные расширения за часть канонического пакета.
`packages/labs-template/src/rng.ts` оставить отдельной follow-up задачей: это
шаблон с собственной моделью распространения, и его слепой sibling-import может
сломать шаблон при копировании.

### Критерии приёмки пилота

- `variation.ts` импортирует один источник `mulberry32`; публичный экспорт и
  сигнатуры `varyGraph`/`rerollSeeds`/`randomizeGraph` не меняются.
- Копия пакета имеет явную версию и provenance; тесты используют golden-векторы
  `0/42/9999` и проходят вместе с существующими material regression tests.
- Импорт пакета сам по себе не меняет выходы материалов. Любое расхождение —
  остановка миграции и анализ причины, а не обновление golden-данных.
- Упоминания `Math.random()` остаются отдельной P-0004 находкой; успешный тест
  импорта не объявляет весь проект детерминированным.

**Граница полномочий:** PR #1 открыт. Этот план не разрешает хабу менять его или
`main` mat. Перед любой внешней правкой нужно отдельное подтверждение владельца;
до этого пилот остаётся read-only предложением.
