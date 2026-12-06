# LABS — Chromium для браузерных и визуальных проверок

Пять проверенных вариантов: `playwright-core` (parts.lab.proto-1), `puppeteer-core` (parts.lab.proto-3), программная
распаковка `puppeteer-core` (mat.lab.proto-1), явная распаковка с `LD_LIBRARY_PATH` (parts.lab.proto-2, после общих
правил) и ручная распаковка с `inflate()` (mat.lab.proto-2). Последние три решают одну задачу; mat.lab.proto-1
использует экспорт `setupLambdaEnvironment`, proto-2 задаёт переменную сам, mat.lab.proto-2 распаковывает пакет сам.
Общие правила для любого проекта — после вариантов.

**Рабочая инструкция, проверено 2026-12-03:** Debian 12, Linux x86_64, Node 22.22.3, `@sparticuz/chromium` 158.0.0 (Chromium 158.0.8127.0), `playwright-core` 1.65.2 из lockfile parts.lab.proto-1. Эта комбинация прошла указанные ниже smoke-тесты, а не полную визуальную регрессию или проверку совместимости всех браузеров.

## Изолированная установка для parts.lab.proto-1

Из корня репозитория в одной оболочке (требуется npm registry, свободное место в `/tmp` и Node, подходящий пакету; версия 158.0.0 требует Node `^22.17.0 || ^24.0.0 || >=26.0.0`):

```bash
npm ci
export LABS_BROWSER_HOME="$(mktemp -d /tmp/labs-browser.XXXXXX)"
export TMPDIR="$LABS_BROWSER_HOME/tmp"
mkdir -p "$TMPDIR"
npm install --prefix "$LABS_BROWSER_HOME" --no-save --no-package-lock @sparticuz/chromium@158.0.0
export AWS_LAMBDA_JS_RUNTIME=nodejs22.x
node --input-type=module -e 'const { default: chromium } = await import(`file://${process.env.LABS_BROWSER_HOME}/node_modules/@sparticuz/chromium/build/index.js`); console.log(await chromium.executablePath());'
export BROWSER_PATH="$TMPDIR/chromium"
export LD_LIBRARY_PATH="$TMPDIR/al2023/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
"$BROWSER_PATH" --version
npm run test:worker:browser
```

Для `test:visual` запустите во второй оболочке из корня `npm run dev -- --host 0.0.0.0 --port 5184 --strictPort`, затем в первой:

```bash
export VISUAL_BASE_URL=http://127.0.0.1:5184
export VISUAL_DIR="$LABS_BROWSER_HOME/screenshots" # необязательно
npm run test:visual
```

`VISUAL_BASE_URL` здесь используется локальным Node-процессом теста, а не кодом в браузере пользователя. Остановите сервер после теста. Пути и переменные действуют только в этой оболочке; `/tmp` может очищаться. Чтобы убрать только созданные этой инструкцией временные файлы, после остановки тестов выполните `rm -rf -- "$LABS_BROWSER_HOME"` при условии, что переменная по-прежнему содержит выданный `mktemp` путь.

Пакет содержит `al2023.tar.br`: при установленном **до импорта** `AWS_LAMBDA_JS_RUNTIME=nodejs22.x` он распаковывает библиотеки в `$TMPDIR/al2023/lib` и Chromium в `$TMPDIR/chromium`. Принудительная настройка окружения применялась только для этой Debian-песочницы и не объявляет её Lambda. Установка `LD_LIBRARY_PATH` в оболочке нужна, чтобы его наследовали тесты и бинарник. Изолированный `TMPDIR` важен: `executablePath()` возвращает уже существующий `$TMPDIR/chromium`, не проверяя его версию, и может пропустить распаковку библиотек. Не удаляйте чужой `/tmp/chromium`.

Для других проектов используйте их lockfile и команды, проверяйте совместимость конкретной версии Playwright и браузера; данная комбинация не гарантирует все функции протокола. Пакет поставляет Linux headless shell, не полноценный GUI; macOS/Windows и другие архитектуры требуют другого способа установки (например, браузера Playwright) и отдельной проверки. См. [репозиторий и документацию Sparticuz](https://github.com/Sparticuz/chromium/tree/v158.0.0) и [Playwright](https://github.com/microsoft/playwright).

## Вариант puppeteer-core (parts.lab.proto-3)

**Проверено 2026-12-04:** Linux x86_64, Node 22.22.3, `@sparticuz/chromium` 158.0.0 (HeadlessChrome 158.0.8127.0),
`puppeteer-core` 26.0.0. Установка с нуля в пустом каталоге: 26 пакетов, 107 МБ, около 6 с; WebGL 2.0
(SwiftShader) доступен. В proto-3 оба пакета — `devDependencies`, команда `npm run visual` (`scripts/visual.ts`).

**В проекте** (пакеты уже в lockfile):

```bash
npm ci
npm run build && npm run visual        # скриншоты в .visual/ (в Git не коммитятся)
```

**Проверить браузер отдельно** — пустой временный каталог, ничего не остаётся в проекте:

```bash
export LABS_BROWSER_HOME="$(mktemp -d /tmp/labs-browser.XXXXXX)"
export TMPDIR="$LABS_BROWSER_HOME/tmp"; mkdir -p "$TMPDIR"
cd "$LABS_BROWSER_HOME" && npm init -y >/dev/null
npm install --no-audit --no-fund @sparticuz/chromium@158.0.0 puppeteer-core@26.0.0
cat > smoke.mjs <<'JS'
process.env.AWS_LAMBDA_JS_RUNTIME ??= "nodejs22.x";   // до импорта пакета, иначе нет libnspr4.so
const { default: chromium } = await import("@sparticuz/chromium");
const { default: puppeteer } = await import("puppeteer-core");
const browser = await puppeteer.launch({ args: chromium.args, executablePath: await chromium.executablePath(), headless: true });
const page = await browser.newPage();
await page.setContent("<canvas id=c></canvas>");
console.log(await browser.version(), await page.evaluate("!!document.getElementById('c').getContext('webgl2')"));
await browser.close();
JS
node smoke.mjs                          # HeadlessChrome/158.0.8127.0 true
cd - && rm -rf -- "$LABS_BROWSER_HOME"
```

**Подводные камни, найденные в proto-3:**
- `AWS_LAMBDA_JS_RUNTIME` задаётся **до** `import("@sparticuz/chromium")` (динамический импорт после присваивания);
  без неё пакет вне Lambda не распаковывает библиотеки, и запуск падает на `libnspr4.so`. `LD_LIBRARY_PATH` вручную
  в этом варианте не понадобился: процесс получает его от пакета.
- Скрипт на **tsx** (esbuild с `keepNames`) оборачивает функции в `__name(...)`; в странице такой функции нет, и
  `page.evaluate(fn)` падает «__name is not defined». Решение: `page.evaluateOnNewDocument("globalThis.__name = (fn) => fn")`
  или передавать в `evaluate` строку.
- `page.keyboard.press("?")` отправляет `key: "?"`, `code: "Slash"` **без** `shiftKey`: обработчики клавиш
  сопоставляют сначала `event.key`, потом `event.code` (LABS UI-41).
- В шрифтах портативного Chromium нет глифов ◐ ● ○ △: значки в интерфейсе — SVG или слова, иначе на скриншоте «тофу».
- Сервер для проверки — `vite preview` из того же Node-процесса (`import { preview } from "vite"`): порт берётся
  из `server.resolvedUrls`, отдельная оболочка не нужна.
- Проверка «модель видна» по отличию от цвета угла бесполезна на градиентном фоне; работает доля пикселей центра
  с локальным перепадом яркости (proto-3: телефон ≈ 60 %, 1440 px ≈ 28 %; порог 1 %).

## Программная распаковка для puppeteer-core (mat.lab.proto-1)

Варианты выше задают `AWS_LAMBDA_JS_RUNTIME` до импорта пакета — этого достаточно, когда переменная доступна скрипту.
Если распаковкой управляет сам тест, используйте экспорты `inflate` и `setupLambdaEnvironment`; проверено в
mat.lab.proto-1 2026-12-04 (`npm run test:visual`, puppeteer-core 26.1.1, Debian 12):

```ts
import chromium, { inflate, setupLambdaEnvironment } from "@sparticuz/chromium";
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const projectRoot = /* корень проекта: fileURLToPath(new URL("../..", import.meta.url)) или process.cwd() */;
const alLib = join(tmpdir(), "al2023", "lib");
if (!existsSync(alLib)) {
  await inflate(join(projectRoot, "node_modules/@sparticuz/chromium/bin/al2023.tar.br"));
}
setupLambdaEnvironment(alLib); // LD_LIBRARY_PATH → распакованные libnspr4/libnss3 и др.
chromium.setGraphicsMode = true; // программный SwiftShader — строго до executablePath()
const executablePath = await chromium.executablePath(); // Chromium распаковывается при необходимости
```

Дальше `chromium.launch({ executablePath, args: chromium.args })` в puppeteer-core (флаги `--no-sandbox` — по общим
правилам ниже). `setGraphicsMode = true` включает программный рендеринг: без него WebGL-контекст в headless может
остаться пустым, и проверка «сцена отрисовывается» даст ложный результат. Способ с переменной окружения и программный
взаимозаменяемы — выберите один и распаковывайте библиотеки только в изолированный каталог этой инструкции.

## Общие правила для любого проекта LABS

1. Браузер для проверок — `@sparticuz/chromium` (Linux x86_64 headless) с `puppeteer-core` или `playwright-core`;
   оба пакета только в `devDependencies`, версии закреплены lockfile и записаны в этом файле с датой проверки.
2. Обязательный минимум на каждом экране (LABS QA-02): нет ошибок страницы и `console.error`, нет горизонтальной
   прокрутки, кнопки на сенсорных экранах ≥ 44 px, сцена отрисована и модель видна, тема та, что ожидалась.
3. Экраны (QA-03): 360 × 780, 780 × 360, 768 × 1024, 1024 × 768, 1440 × 900, 1920 × 1080; светлая тема — минимум
   на узком и широком. Скриншоты просматриваются глазами (пересечения, z-fighting, обрезанный текст) и в Git не попадают.
4. Если версия браузера или пакета меняется, smoke выше повторяется и результат записывается сюда.

## Что проверять и чего не утверждать

В данном запуске `test:visual` прошёл для 1440×900 и 360×800: изменение изображения при AO, сечение, подписи и единицы полей, PNG и GLB (загрузка Three.js). `test:worker:browser` проверил production single-file: обычный Worker, реальную ошибку компиляции, fallback и JSON, некорректные параметры и разрыв сетки. Это smoke-тесты: нет эталонного pixel-diff, проверки всех разрешений, реальных GPU, доступности или других браузеров. Для полноценной регрессии отдельно фиксируйте базовые изображения, версию браузера и ОС, шрифты, GPU/рендерер, viewport/DPR, данные, допуски и процедуру ревью; проверяйте стабильность повторных запусков.

Тестовые сценарии этого проекта используют `--no-sandbox` и программный SwiftShader. Отключение sandbox снижает безопасность: запускайте только доверенный код в изолированной среде, не рассматривайте эти флаги как настройку production-браузера и не проверяйте ими недоверенный контент. Визуальный результат со SwiftShader может отличаться от реального GPU. Зависимости, лицензии и обновления оцениваются заново; в этом проекте Chromium временный, а не production-зависимость.

## Вариант puppeteer-core с явной распаковкой (parts.lab.proto-2)

Дополняет раздел proto-3 выше: браузер и драйвер те же, но библиотеки AL2023 распаковываются явно, поэтому запуск
не зависит ни от переменной окружения, ни от порядка импортов, ни от кэша в `/tmp`.

**Проверено 2026-12-04 в parts.lab.proto-2:** Debian 12, x86_64, Node 22.22.3, `@sparticuz/chromium` 158.0.0
(HeadlessChrome 158.0.8127.0), `puppeteer-core` 26.0.0. WebGL2 работает через ANGLE → Vulkan → SwiftShader
(«SwiftShader Device (Subzero)»). Рабочий скрипт — `scripts/visual-check.mjs` (`npm run visual`); на чистом `/tmp`
он проходит 6 из 6 деталей выборки, а с `PARTS=all` — 26 из 26. Способ запуска взят из mat.lab.proto-2
`scripts/visual-check.mjs`; mat.lab.proto-1 `tests/visual/smoke.mjs` (@`dba0ee3`) делает то же самое.

### Установка

```bash
npm i -D @sparticuz/chromium@^158 puppeteer-core@^26   # браузер не скачивается отдельно: он внутри пакета (.br-архивы)
```

Системные пакеты не нужны: в `node_modules/@sparticuz/chromium/bin/` лежат `chromium.br`, `swiftshader.tar.br`,
`fonts.tar.br` и `al2023.tar.br` (libnspr4, libnss3 и др. из Amazon Linux 2023). Пакет поддерживает только Linux x86_64/arm64
и headless-режим. Node — `^22.17 || ^24 || >=26` (см. выше).

### Минимальный устойчивый запуск

Мы рекомендуем этот вариант: библиотеки распаковываются явно, и успех не зависит от кэша в `/tmp` и от порядка импортов.

```js
import { existsSync } from 'node:fs';
import path from 'node:path';
import chromium, { inflate } from '@sparticuz/chromium';
import puppeteer from 'puppeteer-core';

const lib = '/tmp/al2023/lib';
if (!existsSync(lib)) await inflate(path.resolve('node_modules/@sparticuz/chromium/bin/al2023.tar.br'));
process.env.LD_LIBRARY_PATH = [lib, '/tmp', process.env.LD_LIBRARY_PATH].filter(Boolean).join(':');

const browser = await puppeteer.launch({
  args: [...chromium.args, '--enable-unsafe-swiftshader', '--disable-dev-shm-usage'],
  executablePath: await chromium.executablePath(),
  headless: 'shell',
});
```

Флаги `--no-sandbox` и программный GL уже входят в `chromium.args`. Ограничения по безопасности — как в разделе
proto-1 выше: запускать только доверенный код.

Второй рабочий вариант — переменная окружения **до запуска процесса**:
`AWS_LAMBDA_JS_RUNTIME=nodejs22.x node script.mjs`. Тогда пакет сам распакует `al2023` и выставит `LD_LIBRARY_PATH`.

### Найденные ловушки (2026-12-04, Node 22.22.3; первые три и строка про WebGL воспроизведены отдельными скриптами, остальные встречены при разработке `visual-check.mjs`; ловушки proto-3 — в его разделе выше)

| Симптом | Причина | Решение |
| --- | --- | --- |
| `/tmp/chromium: error while loading shared libraries: libnspr4.so` на чистом `/tmp`, без переменных | Вне Lambda пакет не распаковывает `al2023.tar.br` | явный `inflate` (см. выше) или `AWS_LAMBDA_JS_RUNTIME` до запуска |
| Та же ошибка, хотя `process.env.AWS_LAMBDA_JS_RUNTIME ??= 'nodejs22.x'` стоит в скрипте | Пакет подключён **статическим** `import`: в ESM он выполняется раньше тела модуля и не видит переменную | динамический `await import()` после присваивания (так в proto-3, раздел выше), переменная снаружи процесса или явная распаковка |
| Та же ошибка после очистки `/tmp/al2023`, если `/tmp/chromium` остался | `executablePath()` сразу возвращает готовый `/tmp/chromium` и пропускает распаковку библиотек | проверять наличие `/tmp/al2023/lib` отдельно (см. код выше) или изолированный `TMPDIR` (см. раздел proto-1) |
| WebGL2 не создаётся, `getContext('webgl2') === null` | Потеряны аргументы пакета: в 158 `chromium.args` уже содержит `--use-angle=swiftshader`, `--enable-unsafe-swiftshader`, `--in-process-gpu`, `--no-sandbox` | всегда передавать `[...chromium.args, …]`, а не свой список; явный `--enable-unsafe-swiftshader` — только страховка (без него WebGL2 в 158 тоже работает, проверено) |
| После проверки висит `vite preview` и порт занят | `kill` обёртки `npx`/`npm` не доходит до дочернего vite | запускать `node_modules/.bin/vite` с `detached: true`, останавливать `process.kill(-pid)` (вся группа) |
| После `page.goto` со сменой только `#hash` состояние не меняется | Навигация по хэшу не перезагружает SPA | `page.reload()` после `goto` или новая вкладка |

### Как отличить «модель видна» от «пустого кадра»

Цвет угла и доля «не фона» по всему кадру **не работают**: фон студии — радиальный градиент с виньеткой, а подписи
вьюпорта сами дают «детали». В parts.proto-2 работает такой метод:

1. Анализируется только центральная часть вьюпорта (12 % отступа слева и справа, 14 % сверху и 16 % снизу). PNG декодируется
   в самой странице, без зависимостей.
2. `detail` — доля точек, где яркость меняется больше чем на 6 уровней на 3 px; `spread` — σ яркости.
3. **Калибровка:** тот же замер на сцене без модели должен давать `detail` ≈ 0 % (у нас 0,00 %, σ 0,9). Иначе метрика
   ничего не доказывает.
4. Пороги: `detail` < 1 % — «в кадре нет детали»; σ < 4 — «однотонный кадр». Реальные значения у нас 4,7 … 21 %.
5. Готовность определяется по атрибуту DOM (`data-viewport-state="ready"`), а не по таймеру.

parts.proto-3 (QA-02 и раздел выше) независимо пришёл к тому же признаку — «≥ 1 % пикселей с локальным перепадом
в центральной трети». Это кандидат в общее правило LABS; общий модуль — IDEAS LABS-015.

### CI (шаблон; включает пользователь вручную)

`ubuntu-latest`, Node 22, `npm ci`, `npm run visual`, артефакт `screenshots/` через `actions/upload-artifact@v4`
с `if: always()`. Скриншоты в Git не коммитятся. Пример: parts.proto-2 `.github/workflows-updates/ci.yml`, задание `visual`.

### Кто что использует (package.json, 2026-12-04)

| Проект | Браузер | Драйвер |
| --- | --- | --- |
| parts.proto-1 | `@sparticuz/chromium` 158 (временно, вне package.json) | `playwright-core` 1.65.2 |
| parts.proto-2 | `@sparticuz/chromium` ^158 | `puppeteer-core` ^26 |
| parts.proto-3 | `@sparticuz/chromium` ^158 | `puppeteer-core` ^26 |
| parts.proto-4 | `@sparticuz/chromium` 158.0.0 | `playwright-core` 1.65.2 |
| mat.proto-1, mat.proto-2 | `@sparticuz/chromium` ^158 | `puppeteer-core` ^26 |
| cinematic.lab.proto-6 | `@sparticuz/chromium` ^153 | `playwright-core` ^1.65.1 |
| archon.lab.proto-1 | `@sparticuz/chromium` ^141 | `@playwright/test` ^1.55.1 |

Предложение: выровнять всех на 158 (EN-03 proto-3: «одна мажорная версия во всех проектах»). Драйвер можно оставить
по выбору проекта, потому что приёмы выше не зависят от драйвера.

## Вариант puppeteer-core с ручной распаковкой (mat.lab.proto-2)

Проверено 2026-12-04: Debian-песочница, Node 22.22.3, `@sparticuz/chromium` 158.0.0,
`puppeteer-core` ^26.0.0; скрипт `scripts/visual-check.mjs` и пакет-референс
`packages/labs-visual/` в mat.proto-2. Сценарий: `<canvas>` и живой
WebGL2-контекст (SwiftShader), отсутствие `console.error`/`pageerror`, скриншоты
1600×1000, клик по элементу каталога (`data-library-item`) и второй кадр; PASS на
dev-сервере (79 материалов, WebGL2 software-рендер).

Отличия от инструкции mat.lab.proto-1 выше:

- Вне AWS Lambda пакет не распаковывает `al2023.tar.br`: скрипт делает это вручную
  через `inflate()` того же пакета и прописывает `LD_LIBRARY_PATH` из `/tmp/al2023/lib`
  (+ `/tmp/al2023/nss`). Трюк с `AWS_LAMBDA_JS_RUNTIME` из инструкции выше тоже работает,
  но ручная распаковка не зависит от деталей версии пакета.
- `page.goto(..., waitUntil: "domcontentloaded")` + `page.waitForFunction(...)` вместо
  `networkidle0`: со SwiftShader первый бейк занимает секунды, `networkidle0` даёт
  тайм-аут навигации.
- Флаги: `chromium.args` (graphics mode включён по умолчанию) + `--disable-dev-shm-usage`;
  `headless: "shell"`; шрифты Inter/JetBrains Mono инлайнятся в single-file сборку,
  поэтому проверка не зависит от сетевой загрузки шрифтов.
- Ключевые элементы каталога помечаются `data-*`-атрибутами для стабильных селекторов.

Границы те же, что и выше: SwiftShader ≠ реальный GPU; smoke ≠ визуальная регрессия;
отключение sandbox — только для доверенного кода в изолированной среде. Актуальная
инструкция копирования — `packages/labs-visual/README.md` в mat.proto-2.

## История изменений

- 2026-12-04 · mat.lab.proto-2 (запись в Drive, ветка `arena/0a4cc008-mat-lab-proto-2`):
  вариант «puppeteer-core с ручной распаковкой» возвращён при слиянии (labs.sync-check/1):
  раздел был в локальной копии, но потерялся в переработанной Drive-версии; интро
  «Четыре проверенных варианта» → «Пять».
- 2026-12-04 · parts.lab.proto-2: раздел «Вариант puppeteer-core с явной распаковкой», таблица ловушек, метод
  «модель видна», CI, матрица использования. Слиты по трём версиям (SYNC.md): текст proto-1 и раздел proto-3
  «Вариант puppeteer-core» + «Общие правила» из parts.lab.proto-3 `standards/shared/`@`4b5496a` (в Drive его ещё не было).
  Ни один чужой абзац не изменён; повторы proto-3 из нашего раздела убраны.
- 2026-12-04 · mat.lab.proto-1 (запись в Drive 13:53): «Программная распаковка для puppeteer-core».
- 2026-12-04 · parts.lab.proto-3 @`4b5496a`: вариант puppeteer-core, общие правила (в репозитории proto-3).
- 2026-12-03 · parts.lab.proto-1 @`0740d95`: первая версия (playwright-core, изолированный `TMPDIR`).
