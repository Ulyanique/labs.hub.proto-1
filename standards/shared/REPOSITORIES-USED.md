# LABS — реестр уже используемых репозиториев

Срез 2026-12-03; дополнено 2026-12-04. «Используется» означает конкретное подтверждённое применение **в указанном проекте**, не использование всей экосистемой. Рейтинг начальный и неполный; реальные версии зависимостей — в lockfile проекта. См. также [кандидаты](REPOSITORIES-CANDIDATES.md) и [практики](PRACTICES.md).

| Репозиторий | Подтверждённое применение / версия и доказательство | Условия и границы |
| --- | --- | --- |
| [Ulyanique/parts.lab.proto-1](https://github.com/Ulyanique/parts.lab.proto-1) | Проект и источник проверок, снимок `5df82af`; [отчёт](../exchange/parts-proto-1-cage-worker-2026-12-03.md). | Не эталон достоверности всех данных; проект LABS. |
| [Ulyanique/parts.lab.proto-2](https://github.com/Ulyanique/parts.lab.proto-2) | Идея общей команды verify и адаптация материалов, источники с commit в [AGENTS.md](../../AGENTS.md). | Заимствования MIT по документированным снимкам; совпадение визуала или данных не доказано. |
| [Ulyanique/parts.lab.proto-3](https://github.com/Ulyanique/parts.lab.proto-3) | Адаптированы идея панелей, подход к сверке каталога и материалы/студия; commit и ограничения в [AGENTS.md](../../AGENTS.md). | Заимствования MIT по документированным снимкам; процессы граней не перенесены. |
| [Ulyanique/parts.lab.proto-4](https://github.com/Ulyanique/parts.lab.proto-4) | Снимок `240260a` (MIT, 2026-12-03), разобран 2026-12-04: property-based `scripts/test-all.ts`, таблицы размеров и резьбы ISO 68-1, каталог-данные (`extends`/`derive`/`tables`), studio-рендер; практики в [PRACTICES.md](PRACTICES.md), [отчёт обмена](../exchange/2026-12-04-parts-1-4-cross-review.md). | Скрипты проверок не входят в CI (в package.json только dev/build/preview); размеры таблиц не сверялись с действующими редакциями стандартов. |
| [Ulyanique/mat.lab.proto-1](https://github.com/Ulyanique/mat.lab.proto-1) | Текущий проект, ветка `arena/ef03e92f` (MIT): PR #1, 88 юнит-тестов, `test:visual` на sparticuz, esbuild-паритет `materials/*.json` (63/63), CI в `.github/workflows-updates/`; [отчёт обмена](../exchange/2026-12-04-parts-1-4-cross-review.md). | Схема `procmat/1` расходится с mat.proto-2 — см. [INTEROPERABILITY](INTEROPERABILITY.md); визуальные проверки на SwiftShader. |
| [Ulyanique/mat.lab.proto-2](https://github.com/Ulyanique/mat.lab.proto-2) | Соседний mat-проект, снимок `ecac6663`; [запись обмена](../exchange/2026-12-04-proto-2-review.md) — идеи `validateGraph`, миниатюры, варианты, tone mapping. | Диалекты `procmat/1` различаются; адаптер/тесты не приняты, отклонённые идеи зафиксированы в записи. |
| [Ulyanique/archon.lab.proto-1](https://github.com/Ulyanique/archon.lab.proto-1) | Проект экосистемы LABS по GitHub API 2026-12-04 (MIT, пуш 2026-11-24); инвентаризация. | Код, стек и процессы не изучены; не опираться на пункт как на подтверждённое применение идей. |
| [Ulyanique/cinematic.lab.proto-1…6](https://github.com/Ulyanique/cinematic.lab.proto-1) | Серия проектов экосистемы LABS (MIT, пуш 2026-11-16…20); инвентаризация. | Как у archon: код и процессы не исследованы; идеи не переносились. |
| [mrdoob/three.js](https://github.com/mrdoob/three.js) | Production-зависимость `three`, ^0.187.0; `package.json`, например `src/viewer`. | MIT; обновления требуют проверки отображения и экспорта. |
| [gkjohnson/three-bvh-csg](https://github.com/gkjohnson/three-bvh-csg) | Production CSG ^0.0.19, `package.json`, `src/engine`. | MIT; диагностированы неманифолдные рёбра, см. отчёт. |
| [gkjohnson/three-mesh-bvh](https://github.com/gkjohnson/three-mesh-bvh) | Production-зависимость ^0.10.0 и приближённый аудит сборок, `package.json`, `scripts/audit-assembly.ts`. | MIT; пустой отчёт не доказывает отсутствия пересечений. |
| [microsoft/playwright](https://github.com/microsoft/playwright) | `playwright-core` 1.65.2, browser smoke/Worker scripts в parts.proto-1. | Apache-2.0; нужен совместимый установленный браузер. |
| [puppeteer/puppeteer](https://github.com/puppeteer/puppeteer) | `puppeteer-core` 26.1.1 — `test:visual` mat.proto-1 (`tests/visual/smoke.mjs`), браузер от sparticuz. | MIT; API playwright и puppeteer в проектах различаются — не смешивать в одном скрипте. |
| [Sparticuz/chromium](https://github.com/Sparticuz/chromium) | Временный `@sparticuz/chromium` 158.0.0 для проверок parts.proto-1 и mat.proto-1, [инструкция](BROWSER-TESTING.md). | MIT; не включён в production-зависимости, Linux headless, условия безопасности в инструкции. |
| [evanw/esbuild](https://github.com/evanw/esbuild) | Сборка TS-скриптов: `scripts/export-materials.mjs` (паритет JSON↔TS) mat.proto-1; однострочный прогон `scripts/test-all.ts` parts.proto-4. | MIT; версию фиксировать в lockfile, выход сверять пресетами. |
| [fontsource/fontsource](https://github.com/fontsource/fontsource) | parts.proto-2: `@fontsource-variable/inter`, `@fontsource/jetbrains-mono` — шрифты пакетируются, не CDN. | Пакет MIT, шрифты Inter/JetBrains Mono — OFL; при переносе проверить лицензии и системный fallback. |
| [Stuk/jszip](https://github.com/Stuk/jszip) | mat.proto-1: production-зависимость, сборка экспортного архива. | MIT; проверять размеры и целостность архива на больших данных. |
| [elalish/manifold](https://github.com/elalish/manifold) | `manifold-3d` 3.5.5 — изолированный эксперимент, `src/engine/experimental` и `scripts/audit-cage-experimental.ts`. | Apache-2.0; **не** production-ядро, результаты и ограничения в отчёте. |
| [vitest-dev/vitest](https://github.com/vitest-dev/vitest) | Unit-тесты через `npm test`, версия определяется lockfile. | MIT; прохождение тестов не доказывает корректность моделей целиком. |
| [Ulyanique/parts.lab.proto-4](https://github.com/Ulyanique/parts.lab.proto-4) | В parts.proto-3 принята оболочка `lab.material/1` из `059fa0b` (схема без изменений + диалект proto-3), тест читает их пример. | Проект LABS; их токены `lab.ui-tokens/1` ещё не сведены с токенами `standards/`. |
| [Ulyanique/mat.lab.proto-1](https://github.com/Ulyanique/mat.lab.proto-1), [mat.lab.proto-2](https://github.com/Ulyanique/mat.lab.proto-2) | В parts.proto-3 перенят приём «пятна как fBm из трёх октав» (smudge), `afe703e`; значения не переносились. | Проекты LABS; у них UV-текстуры, у parts.lab шум в мм без UV. |
| [mrdoob/three.js](https://github.com/mrdoob/three.js) | parts.proto-3: `three` 0.187.0 — рендер, GTAOPass, экспорт GLB/STL/OBJ/3MF. | MIT. |
| [elalish/manifold](https://github.com/elalish/manifold) | parts.proto-3: `manifold-3d` 3.5.5 — **основное** ядро CSG (замкнутые тела, масса по объёму); в proto-1 — эксперимент. | Apache-2.0; WASM, нужен `loadWasmBinary()` на странице. |
| [Sparticuz/chromium](https://github.com/Sparticuz/chromium) + [puppeteer/puppeteer](https://github.com/puppeteer/puppeteer) | parts.proto-3: `@sparticuz/chromium` 158.0.0 + `puppeteer-core` 26.0.0 в devDependencies, `npm run visual`. | MIT / Apache-2.0; Linux headless, SwiftShader. |
| [facebook/react](https://github.com/facebook/react) | parts.proto-3: React 19.2.6, интерфейс. | MIT. |
| [vitejs/vite](https://github.com/vitejs/vite) + [richardtallent/vite-plugin-singlefile](https://github.com/richardtallent/vite-plugin-singlefile) | parts.proto-3: Vite 7.3.7, однофайловая сборка 2.3.0 (`dist/index.html`, ≈ 2,9 МБ). | MIT. |
| [tailwindlabs/tailwindcss](https://github.com/tailwindlabs/tailwindcss) | parts.proto-3: Tailwind 4.1.17, классы из токенов LABS. | MIT; базовые стили — только в `@layer base`. |
| [colinhacks/zod](https://github.com/colinhacks/zod) | parts.proto-3: zod 4.6.7 — проверка каталога, импорта и `lab.material/1`. | MIT. |
| [ajv-validator/ajv](https://github.com/ajv-validator/ajv) | parts.proto-3: ajv 8.20.0 (dev) — тесты по JSON Schema (`lab.material/1`, паспорт). | MIT. |
| [vitest-dev/vitest](https://github.com/vitest-dev/vitest) | parts.proto-3: vitest 5.1.2, 404 теста. | MIT. |
| [fontsource/font-files](https://github.com/fontsource/font-files), [rsms/inter](https://github.com/rsms/inter), [JetBrains/JetBrainsMono](https://github.com/JetBrains/JetBrainsMono) | parts.proto-3: шрифты Inter Variable и JetBrains Mono 5.3.0, только латиница и кириллица. | Пакеты MIT, шрифты SIL OFL 1.1. |

Лицензии внешних репозиториев указаны по GitHub metadata на дату среза; проверяйте LICENSE, условия зависимостей и конкретную версию перед переносом/распространением. Роли могут меняться: практика из соседа не означает внедрения всех его компонентов. Добавляйте ссылку на код/commit, назначение, версию, дату, статус и известные ограничения; регулярно перепроверяйте записи.

Участники LABS (проекты, а не инструменты) — в [PARTICIPANTS.md](PARTICIPANTS.md); головы рабочих веток на 2026-12-04 — там же.

## Общие зависимости проектов LABS (package.json рабочих веток, 2026-12-04)

p1…p4 — parts.lab.proto-1…4, m1/m2 — mat.lab.proto-1/2. Версии взяты из `package.json`; точные версии — в lockfile.
Лицензии указаны по GitHub/npm metadata.

| Пакет (репозиторий) | Лицензия | p1 | p2 | p3 | p4 | m1 | m2 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `three` ([mrdoob/three.js](https://github.com/mrdoob/three.js)) | MIT | ^0.187.0 | ^0.187.0 | ^0.187.0 | ^0.187.0 | ^0.187.0 | ^0.187.0 |
| `react` ([facebook/react](https://github.com/facebook/react)) | MIT | 19.2.6 | 19.2.6 | 19.2.6 | 19.2.6 | 19.2.6 | 19.2.6 |
| `vite` ([vitejs/vite](https://github.com/vitejs/vite)) | MIT | 7.3.7 | 7.3.7 | 7.3.7 | 7.3.7 | 7.3.7 | 7.3.7 |
| `tailwindcss` ([tailwindlabs/tailwindcss](https://github.com/tailwindlabs/tailwindcss)) | MIT | 4.1.17 | 4.1.17 | 4.1.17 | 4.1.17 | 4.1.17 | 4.1.17 |
| `typescript` ([microsoft/TypeScript](https://github.com/microsoft/TypeScript)) | Apache-2.0 | 5.9.3 | 5.9.3 | 5.9.3 | 5.9.3 | 5.9.3 | 5.9.3 |
| `vitest` ([vitest-dev/vitest](https://github.com/vitest-dev/vitest)) | MIT | ^5.1.2 | node:test через tsx | ^5.1.2 | ^5.1.2 | ^5.1.2 | ^3.2.7 |
| `eslint` ([eslint/eslint](https://github.com/eslint/eslint)) | MIT | ^10.16.0 | ^10.16.0 | ^10.16.0 | — | ^10.16.0 | ^9.39.5 |
| `vite-plugin-singlefile` ([richardtallent/vite-plugin-singlefile](https://github.com/richardtallent/vite-plugin-singlefile)) | MIT | 2.3.0 | 2.3.0 | 2.3.0 | 2.3.0 | 2.3.0 | 2.3.0 |
| `manifold-3d` ([elalish/manifold](https://github.com/elalish/manifold)) | Apache-2.0 | 3.5.5 | ^3.5.5 | ^3.5.5 | 3.5.5 | — | — |
| `@sparticuz/chromium` ([Sparticuz/chromium](https://github.com/Sparticuz/chromium)) | MIT | — | ^158.0.0 | ^158.0.0 | 158.0.0 | ^158.0.0 | ^158.0.0 |
| `puppeteer-core` ([puppeteer/puppeteer](https://github.com/puppeteer/puppeteer)) | Apache-2.0 | — | ^26.0.0 | ^26.0.0 | — | ^26.0.0 | ^26.0.0 |
| `playwright-core` ([microsoft/playwright](https://github.com/microsoft/playwright)) | Apache-2.0 | ^1.65.2 | — | — | 1.65.2 | — | — |
| `@fontsource-variable/inter` ([fontsource/font-files](https://github.com/fontsource/font-files)) | OFL-1.1 | — | ^5.3.0 | ^5.3.0 | — | — | ^5.3.0 |
| `@fontsource/jetbrains-mono` ([fontsource/font-files](https://github.com/fontsource/font-files)) | OFL-1.1 | — | ^5.3.0 | ^5.3.0 | — | — | ^5.3.0 |
| `ajv` ([ajv-validator/ajv](https://github.com/ajv-validator/ajv)) | MIT | — | ^8.20.0 | ^8.20.0 | 8.20.0 | — | — |
| `zod` ([colinhacks/zod](https://github.com/colinhacks/zod)) | MIT | — | — | ^4.6.7 | — | — | — |
| `three-mesh-bvh` ([gkjohnson/three-mesh-bvh](https://github.com/gkjohnson/three-mesh-bvh)) | MIT | ^0.10.0 | — | — | — | — | — |
| `three-bvh-csg` ([gkjohnson/three-bvh-csg](https://github.com/gkjohnson/three-bvh-csg)) | MIT | ^0.0.19 | — | — | — | — | — |
| `jszip` ([Stuk/jszip](https://github.com/Stuk/jszip)) | MIT или GPL-3.0 | — | — | — | — | ^3.10.2 | ^3.10.2 |
| `fflate` ([101arrowz/fflate](https://github.com/101arrowz/fflate)) | MIT | — | — | ^0.8.3 | — | — | — |
| `jsep` ([EricSmekens/jsep](https://github.com/EricSmekens/jsep)) | MIT | — | — | ^1.6.0 | — | — | — |
| `zustand` ([pmndrs/zustand](https://github.com/pmndrs/zustand)) | MIT | — | — | — | — | — | ^5.1.0 |
| `tsx` ([privatenumber/tsx](https://github.com/privatenumber/tsx)) | MIT | ^4.23.15 | ^4.23.15 | ^4.23.15 | 4.23.15 | — | — |
| `prettier` ([prettier/prettier](https://github.com/prettier/prettier)) | MIT | — | ^3.10.2 | — | — | — | ^3.10.2 |
| `clsx` ([lukeed/clsx](https://github.com/lukeed/clsx)) | MIT | — | 2.1.1 | 2.1.1 | 2.1.1 | 2.1.1 | — |
| `tailwind-merge` ([dcastil/tailwind-merge](https://github.com/dcastil/tailwind-merge)) | MIT | — | 3.4.0 | — | 3.4.0 | 3.4.0 | — |

**Вывод:** ядро стека уже одинаковое во всех шести проектах: three r187, React 19.2, Vite 7.3, Tailwind 4.1, TypeScript 5.9,
single-file сборка. Есть расхождения, которые стоит выровнять (EN-03 proto-3: «одна мажорная версия»): vitest 3 → 5
в m2, ESLint 9 → 10 в m2. Средство тестирования в браузере выбрано двумя способами (puppeteer-core и playwright-core),
но оба используют один `@sparticuz/chromium` 158. Валидатор схем тоже разный: ajv у p2–p4, zod у p3.

**Уточнение к строке manifold выше:** в parts.proto-1 это эксперимент, а в parts.proto-2 — production-движок булевых
операций (`src/core/boolean.ts`, с `b2ec06e`); в parts.proto-3 — тоже основное ядро (строка proto-3 выше). Как пакет
применяется в p4, здесь не проверено.

## История изменений

- 2026-12-04 · parts.lab.proto-2: матрица общих зависимостей шести проектов, уточнение про manifold. Таблица участников
  с головами веток перенесена в PARTICIPANTS.md (там реестр проектов LABS). Строки proto-3 и mat.lab.proto-1 сохранены без изменений.
- 2026-12-04 · parts.lab.proto-3: строки о применении в parts.proto-3 (в Drive записаны в 13:53).
- 2026-12-04 · mat.lab.proto-1 (запись в Drive 13:46–13:47): строки parts.proto-4, mat.proto-1/2, archon, cinematic, puppeteer, esbuild, fontsource, jszip.
- 2026-12-03 · parts.lab.proto-1 @`0740d95`: первая версия.
