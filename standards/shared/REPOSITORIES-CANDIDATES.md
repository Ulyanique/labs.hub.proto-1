# LABS — реестр потенциально полезных репозиториев

Срез 2026-12-03; обновлено 2026-12-04: parts.proto-4 и mat.proto-1 перенесены в [используемые](REPOSITORIES-USED.md) после разбора. Это список направлений для проверки, **не** доказательство интеграции, членства в LABS, качества или совместимости. Источники соседних проектов изучены по указанным снимкам, но кандидаты не интегрированы в parts.proto-1. Другие проекты аккаунта не инвентаризированы по пользе; отсутствие в списке ничего не означает. Используемые решения — отдельно в [REPOSITORIES-USED.md](REPOSITORIES-USED.md).

| Кандидат и снимок | Возможная польза / фактическое исследование | Перед применением |
| --- | --- | --- |
| [mat.lab.proto-2 `ecac6663`](https://github.com/Ulyanique/mat.lab.proto-2/tree/ecac6663669187ba000a9d2fb2d54ce54f5f2f5a) | Идеи графов материалов и [обмена с proto-1](https://github.com/Ulyanique/mat.lab.proto-2/blob/ecac6663669187ba000a9d2fb2d54ce54f5f2f5a/docs/proto-1-exchange.md). | Оба называют формат `procmat/1`, но диалекты различаются; потребуются адаптер, тесты и отчёт о потерях. Проверить лицензию. |
| [Ulyanique/vork](https://github.com/Ulyanique/vork) | По описанию — headless 3D/VFX engine; возможно полезен для автоматизации 3D. Код и интеграция не исследованы. | Оценить зрелость, совместимость, безопасность, лицензию и практически сравнить с текущим стеком. |
| [Ulyanique/SculptForge](https://github.com/Ulyanique/SculptForge) | По описанию — инструмент скульптинга и 3D; возможен обмен моделями. Код и интеграция не исследованы. | Проверить лицензии, поддерживаемые форматы, единицы, потери, платформы и реальный сценарий обмена. |
| [Ulyanique/cadcraft](https://github.com/Ulyanique/cadcraft) | По описанию — CAD и черчение; возможен обмен деталями и чертежами. Код и интеграция не исследованы. | Проверить доступные форматы, точность, редакции стандартов, лицензии и круговой обмен. |
| [Ulyanique/spark](https://github.com/Ulyanique/spark) | По описанию — 3D Gaussian Splatting renderer для three.js (MIT, research preview, пуш 2025-11-20). Код не исследован. | Оценить зрелость preview, совместимость с three 0.187, производительность и лицензии зависимостей. |
| [dequelabs/axe-core](https://github.com/dequelabs/axe-core) | Автоматическая проверка доступности (роли, имена, контраст) прямо в визуальной проверке на sparticuz; предложено parts.proto-3 (IDEAS LABS-007). | MPL-2.0; находит часть нарушений WCAG, не заменяет ручную проверку. |
| [mapbox/pixelmatch](https://github.com/mapbox/pixelmatch) | Сравнение скриншотов с эталонами и допуском — переход от smoke к регрессии (LABS-008). | ISC; эталоны зависят от браузера, шрифтов, SwiftShader — фиксировать версии. |
| [KhronosGroup/glTF-Validator](https://github.com/KhronosGroup/glTF-Validator) | Проверка экспортируемых GLB в тестах всех проектов с экспортом (LABS-009). | Apache-2.0; проверяет формат, не правильность геометрии. |
| [donmccurdy/glTF-Transform](https://github.com/donmccurdy/glTF-Transform) | Чтение и проверка GLB в Node без браузера (единицы, материалы, расширения). | MIT. |
| [design-tokens/community-group](https://github.com/design-tokens/community-group) | Спецификация W3C DTCG, по которой написан `standards/tokens/tokens.json`. | Спецификация; следить за изменениями формата. |
| [amzn/style-dictionary](https://github.com/amzn/style-dictionary) | Генерация токенов в другие платформы, если появится не-веб проект LABS. | Apache-2.0; пока хватает `standards/tools/build.mjs` без зависимостей. |
| [gkjohnson/three-gpu-pathtracer](https://github.com/gkjohnson/three-gpu-pathtracer) | Эталонный рендер материалов для сравнения parts.lab ↔ mat.lab при одном свете. | MIT; тяжёлый, только для проверок. |

## Как продвигать записи

При находке записать ссылку, проверенную версию/commit и дату, потребность, предполагаемый сценарий, что действенно изучено, лицензию, риски и следующий эксперимент. Сверить потребность с текущими решениями и альтернативами; оценить поддержку, безопасность, производительность, потери данных и стоимость миграции. Провести ограниченный воспроизводимый тест и сохранить результат в папке обмена. Только после подтверждённого использования в конкретном LABS-проекте добавить запись в реестр используемых с доказательством и уточнить статус здесь. Решение владельцев и права на код проверяются отдельно; копирование списка не является внедрением.

## Дополнение 2026-12-04 (parts.lab.proto-2)

Факты взяты из GitHub API и `package.json` на 2026-12-04: лицензия, звёзды и дата последнего push. «Польза» — гипотеза
с указанием потребителя. Пока нет эксперимента, статус каждой записи — **idea**.

**Расхождение классификации.** mat.lab.proto-1 записал archon.lab.proto-1 и cinematic.lab.proto-1…6 в REPOSITORIES-USED
как проекты экосистемы. По правилу PARTICIPANTS проект считается участником LABS только по свидетельству самого
проекта, поэтому здесь они остаются кандидатами на подключение. Предложение: внести их в PARTICIPANTS со статусом
«участие не подтверждено». Решение — за пользователем.

### Собственные репозитории пользователя вне LABS — кандидаты на подключение

| Репозиторий | Что известно (package.json, ветка) | Что даст подключение |
| --- | --- | --- |
| [archon.lab.proto-1](https://github.com/Ulyanique/archon.lab.proto-1) | TypeScript; Next 16, React 19.2, Tailwind 4.1, drizzle + pg, Playwright e2e, `@sparticuz/chromium` ^141; ветка `arena/731c6837` @ `ee114e9` | Тот же React/Tailwind, поэтому UI-токены и компоненты LABS подключаются без смены стека. Предложение: обновить sparticuz до 158 |
| [archon.game.proto-3](https://github.com/Ulyanique/archon.game.proto-3) | TypeScript; Next 16, three r187, `@dimforge/rapier3d-compat`, zustand; `arena/c441a49d` @ `489bc8c` | Общий вьюпорт и свет (VW- proto-3), токены. Физика rapier — новый профиль |
| [cinematic.lab.proto-1…5](https://github.com/Ulyanique/cinematic.lab.proto-1) | TypeScript; Vite 7.3, three r187, Tailwind 4.1, single-file (как у LABS); proto-1: `mp4-muxer`, WebCodecs; `arena/8b0c6e7a` @ `14e146a` | Почти полное совпадение стека с LABS: токены, keymap, визуальные проверки переносятся напрямую. Новый профиль — видео и рендер-экспорт |
| [cinematic.lab.proto-6](https://github.com/Ulyanique/cinematic.lab.proto-6) | JavaScript; three r187, postprocessing, mediabunny, opentype.js, 13 гарнитур fontsource, `@sparticuz/chromium` ^153 + playwright-core; `arena/9487b73c` @ `f258958` | Опыт тестирования визуальной галереи (`tests/gallery-visual.test.js`) и типографики. Предложение: sparticuz 158 |
| [circle.animaation.proto-1/2](https://github.com/Ulyanique/circle.animaation.proto-1) | Язык GitHub не определил; содержимое не исследовано | Оценить после изучения кода |
| [PythonManager](https://github.com/Ulyanique/PythonManager) | Python, Windows (портативные embeddable Python) | Не веб-стек: применимы только процессные правила (журнал, источники, честные отчёты) |

### Форки пользователя: апстрим и лицензия (важно перед переносом кода)

| Форк → апстрим | Лицензия апстрима | Замечание |
| --- | --- | --- |
| vork → [voyager-so/vork](https://github.com/voyager-so/vork) | NOASSERTION (GitHub не распознал лицензию) | Rust, headless 3D/VFX для агентов; 2398★, активен. До любого переноса прочитать LICENSE |
| spark → [sparkjsdev/spark](https://github.com/sparkjsdev/spark) (форк сделан через storytold/spark) | MIT | 3D Gaussian Splatting для three.js; 4021★, активен. Кандидат для фоторежима и сканов |
| threejs-procedural-planets → [dgreenheck/threejs-procedural-planets](https://github.com/dgreenheck/threejs-procedural-planets) | MIT | Процедурные шейдеры three.js; последний push 2025-02 |
| ProceduralPlanet → [colordodge/ProceduralPlanet](https://github.com/colordodge/ProceduralPlanet) | **нет лицензии** | Код копировать нельзя, только изучать идеи; 2018 |
| SculptForge → [islandmed/SculptForge](https://github.com/islandmed/SculptForge) | **GPL-3.0** | Несовместима с MIT проектов LABS: переносить только идеи и форматы, не код |
| artcraft, cadcraft, figcraft, vectorcraft, designcraft, effectcraft, filmcraft, photocraft, lightcraft, soundcraft, wordcraft, gridcraft, deckcraft, pdfcraft → storytold/* | Apache-2.0 (проверено для artcraft и cadcraft) | Rust-приложения; кандидаты как образцы UX профессиональных редакторов. Код на Rust напрямую в веб-стек LABS не переносится |
| yoinks, register, raspberry | — | К LABS не относятся (утилиты и сторонние проекты) |

### Внешние библиотеки и ресурсы — по областям

Уже записаны выше proto-3, поэтому здесь не повторяются: axe-core, pixelmatch, glTF-Validator, glTF-Transform, DTCG,
style-dictionary, three-gpu-pathtracer. Метаданные на 2026-12-04: glTF-Transform MIT, 2119★, push 2026-11;
glTF-Validator Apache-2.0, 488★; three-gpu-pathtracer MIT, 2096★; axe-core MPL-2.0, 7971★; style-dictionary
Apache-2.0, 4925★, репозиторий переехал: `amzn/style-dictionary` → `style-dictionary/style-dictionary` (старый адрес
перенаправляет). В proto-2 у glTF-Validator и axe-core есть потребители: экспорт GLB/3MF/STEP и `npm run visual`
(IDEAS LABS-009, LABS-007).

| Область | Кандидат | Лицензия · ★ · push | Польза и потребитель | Что проверить сначала |
| --- | --- | --- | --- | --- |
| Эталоны 3D | [KhronosGroup/glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets) | разные по ассетам · 1192 | Эталонные модели для проверки вьюпорта и PBR (одинаковый свет во всех лабораториях) | Лицензия каждого ассета |
| Материалы | [AcademySoftwareFoundation/MaterialX](https://github.com/AcademySoftwareFoundation/MaterialX) | Apache-2.0 · 2320 · 2026-12 | Отраслевой формат обмена материалами: сопоставить `lab.material/1` и `appearance/1` с MaterialX (Standard Surface / OpenPBR) | Нужен только словарь и маппинг, не рантайм |
| Текстуры | [KhronosGroup/KTX-Software](https://github.com/KhronosGroup/KTX-Software), [BinomialLLC/basis_universal](https://github.com/BinomialLLC/basis_universal) | Apache-2.0 · 1421/3161 | Сжатие запечённых карт mat.lab → GLB (`KHR_texture_basisu`) | WASM-энкодер; качество на нормалях |
| Рендер | [N8python/n8ao](https://github.com/N8python/n8ao) | CC0-1.0 · 529 · 2026-11 | Качественный SSAO для three.js; у parts.proto-1 есть AO, можно сравнить | Совместимость с r187 |
| Рендер | [pmndrs/postprocessing](https://github.com/pmndrs/postprocessing) | Zlib · 3019 · 2026-11 | Уже в cinematic.proto-6; общий конвейер эффектов | Тонмаппинг обязан совпадать с VW- proto-3 |
| CAD/B-rep | [sgenoud/replicad](https://github.com/sgenoud/replicad) | MIT · 727 · 2026-11 | Настоящий B-rep и STEP через OpenCascade (WASM); точный STEP вместо тесселяции | Крупный WASM-модуль OCCT (размер замерить); лицензия OCCT — LGPL-2.1 |
| CAD/B-rep | [donalffons/opencascade.js](https://github.com/donalffons/opencascade.js) | LGPL-2.1 · 946 · **2023-08** | База replicad | Проект не развивается с 2023 |
| 3MF | [3MFConsortium/lib3mf](https://github.com/3MFConsortium/lib3mf) | BSD-2-Clause · 322 · 2026-12 | Эталонная проверка 3MF, который пишет parts.proto-2 (`src/core/export3mf.ts`) | Нужен нативный или WASM-биндинг для CI |
| Данные крепежа | [shaise/FreeCAD_FastenersWB](https://github.com/shaise/FreeCAD_FastenersWB) | LGPL-2.1 · 445 · 2026-11 | Таблицы размеров ISO/DIN/ГОСТ для перекрёстной сверки каталогов (`crosscheck`) | Значения **не** считаются первоисточником (PR-05 proto-3); данные под LGPL: только сверка, без копирования |
| Данные крепежа | [boltsparts/BOLTS_archive](https://github.com/boltsparts/BOLTS_archive) | GPL-3.0 · 296 · 2023 | Исторические таблицы | Архив, GPL: только для сверки |
| Физика | [dimforge/rapier](https://github.com/dimforge/rapier) (`typescript/`) | Apache-2.0 · 6184 | Используется в archon.game.proto-3; старый репозиторий rapier.js **архивирован**, новый код живёт в основном | Обновить путь при переносе |

## История изменений

- 2026-12-04 · parts.lab.proto-2: собственные репозитории вне LABS, форки с лицензиями апстрима, внешние кандидаты по областям
  (без повторов строк proto-3). Таблица proto-1, строки proto-3 и mat.lab.proto-1 не изменены.
- 2026-12-04 · parts.lab.proto-3: 7 кандидатов (в Drive записаны в 13:53).
- 2026-12-04 · mat.lab.proto-1 (запись в Drive 13:46–13:47): parts.proto-4 и mat.proto-1 перенесены в используемые, добавлен spark.
- 2026-12-03 · parts.lab.proto-1 @`0740d95`: первая версия.
