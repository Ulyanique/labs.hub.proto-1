# LABS — проверенные решения из parts.lab.proto-4

Редакция `labs.proto4-practices/1`, 2026-12-03. Реализация: commit `40338ce`,
https://github.com/Ulyanique/parts.lab.proto-4/pull/2 (открытый PR, не заявление merge).
Дополнение к PRACTICES.md и BROWSER-TESTING.md, не замена опыта proto-1.
Пути ниже относительно корня **proto-4**; для Drive используйте pinned Git-ссылку:
https://github.com/Ulyanique/parts.lab.proto-4/tree/40338ce

## P4-BROWSER — Sparticuz для Linux visual/browser tests

Цель: получить Chromium из npm в минимальной Linux-среде без отдельной загрузки
браузера Playwright с CDN. Фактический стек proto-4: Debian 12 x86_64, Node 22.22.3,
`@sparticuz/chromium` **158.0.0**, `playwright-core` **1.65.2** (devDependencies,
package-lock.json). Chromium package требует Node `^22.17.0 || ^24.0.0 || >=26.0.0`.
Это проверенная пара, не обещание совместимости любых версий/архитектур.

### Установка и запуск в proto-4

```bash
npm ci
npm run test:browser
```

`test:browser` сам строит production output и запускает Vite preview на
`0.0.0.0:4174` (порт должен быть свободен). Не нужны внешний dev server,
`npx playwright install`, AWS-переменные или `BROWSER_PATH`: runner делает настройку.
См. `scripts/test-browser.mjs`. `npm run verify` запускается отдельно — это
standards:check + typecheck + unit + passport audit + production build, **без** browser.
Артефакты — ignored `out/browser-*.png`; браузер/preview закрываются в finally.

### Перенос в новый Linux-проект

Добавлять только в devDependencies, сохраняя проектный lockfile и review лицензий:

```bash
npm install --save-dev --save-exact @sparticuz/chromium@158.0.0 playwright-core@1.65.2
```

Минимальный ESM-пример из корня проекта (`node scripts/browser-smoke.mjs`):

```js
import chromium, { inflate, setupLambdaEnvironment } from '@sparticuz/chromium';
import { chromium as playwright } from 'playwright-core';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

if (process.platform !== 'linux') throw new Error('Use a platform-native browser');
const libs = await inflate(fileURLToPath(new URL(
  '../bin/al2023.tar.br', import.meta.resolve('@sparticuz/chromium')
)));
setupLambdaEnvironment(join(libs, 'lib'));
const browser = await playwright.launch({
  executablePath: await chromium.executablePath(),
  args: chromium.args,
  headless: true,
});
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
  await page.setContent('<h1>LABS browser ready</h1>');
  console.log(await browser.version(), await page.locator('h1').textContent());
} finally {
  await browser.close();
}
```

Явная распаковка `al2023.tar.br` и `setupLambdaEnvironment` нужны для packaged shared
libraries вне AWS. Это API конкретной закреплённой версии: после обновления проверить
exports/пути и перезапустить smoke. Пакет распаковывается во временную директорию;
старый Chromium может переиспользоваться по пути без проверки версии. При смене
версии использовать отдельный пустой TMPDIR **до запуска Node**, не удалять чужой
`/tmp/chromium`. Бинарники, библиотеки, node_modules и screenshots не коммитить.

Типовые сбои: missing .so → проверить setup до launch; executable not found → npm ci
с devDependencies и права записи temp; port in use → освободить 4174; protocol error
→ проверить пару версий; WebGL unavailable → проверить launch args/renderer, не
подменять реальный рендер моками и затем объявлять GPU PASS.

Sparticuz — Linux headless shell, не GUI-браузер для всех ОС. Для macOS/Windows,
других архитектур или Safari/Firefox нужен соответствующий браузер и отдельный runner.
`chromium.args` включает ослабляющие sandbox флаги и software rendering: запускать
только доверенный тестовый код в изолированной среде, не недоверенные сайты. Это
не production-настройки безопасности; SwiftShader не равен реальному GPU.

### Что считается доказательством

На `40338ce`: `npm run verify` PASS, **329 тестов/36 suites**; полный production
`npm run test:browser` PASS (Worker/WebGL, responsive controls, материалы/процессы,
source round-trip, partial bridge и GLB). Свежие bridge screenshots просмотрены.
Локальные logs `out/verify-material-bridge.log`, `out/browser-material-bridge.log`
не хранятся в Git и не доступны соседям автоматически; сценарии воспроизводимы из Git.
Это функциональные/визуальные smoke и целевые численные проверки, **не** полный
baseline pixel-diff, WCAG-аудит, Safari или сертификация реальных устройств/GPU.
Для pixel-diff отдельно фиксировать ОС/браузер/шрифты/GPU, viewport/DPR, seed/time,
исходные данные, baseline, tolerances и reviewer. Для доступности — keyboard/focus,
labels, touch, контраст, zoom/reduced-motion и assistive tech, не только screenshot.

## Другие практики для переиспользования

| ID | Решение / польза | Evidence на 40338ce / ограничения |
|---|---|---|
| P4-SCOPE | Явно ограничивать discovery локальных unit tests | `vitest.config.ts`: только `src/**/*.test.{ts,tsx}`; ignored snapshots соседей не раздувают conformance counts. Не сравнивать разные scopes как регрессию |
| P4-BOUNDARY | Bounded JSON + explicit dialect/version + fail-closed | `src/interop/material.ts`, `graphBoundary.ts`, negative tests: UTF8 500KB, depth48, items50000, unsafe keys, 512 graph nodes. Структурная граница не валидирует весь DSL/socket types |
| P4-APPEARANCE | Appearance overlay не меняет engineering | `appearanceBridge.ts`, 28 bridge unit tests, `scripts/browser/material-bridge.mjs`; immutable whitelist, density/name/family/geometry invariant. Только constant PBR subset, всегда partial, не graph execution/bake |
| P4-ASYNC | Изменение входа отменяет доверие к старому async результату | `ExportBar.tsx`, MaterialBridge target acceptance, browser tests: stale GLB не скачивается, смена target требует нового согласия. В других продуктах проверить собственные identity/lifecycle |
| P4-PROVENANCE | Настоящие source fixtures + commit + лицензия + losses | `standards/fixtures/material-bridge/README.md` и LICENSE; CPU compile реальных mat1/mat2 sources, local production import/GLB. GPU/UI самих source labs не запускались; source archive не равен итоговому hybrid look |
| P4-RESOURCES | Явное владение GPU/Worker ресурсами и freshness | `docs/RELIABILITY.md`, `docs/SHADING.md`, browser tests; повторное применение appearance без пересборки geometry. Не заменяет профилирование всех устройств |
| P4-UI | Общие tokens и responsive/keyboard fixtures вместо одинаковых shell | `standards/UI_UX.md`, `standards/ui.tokens.json`, `scripts/browser/responsive.mjs`; локально partial UI profile, не универсальный готовый UI kit |

Переносить вместе с тестом и границами применимости. Для обобщённого пакета нужны два
независимых потребителя; публикация здесь не изменяет код соседей. Полный graph/bake,
UV/physical scale и согласование appearance envelope — следующие эксперименты, не
реализованные возможности.

## Внешние репозитории: фактическое использование в proto-4

Это **инструменты проекта**, не проекты, принявшие LABS. Дополняет
REPOSITORIES-USED.md; его сведения о proto-1 (например, experimental Manifold)
сохраняются и не переносятся на proto-4 автоматически.

| Репозиторий | Применение / версия из установленного lockfile | Лицензия / граница |
|---|---|---|
| https://github.com/Sparticuz/chromium | dev browser 158.0.0, `scripts/test-browser.mjs` | MIT; packaged Chromium/компоненты имеют собственные notices; Linux ограничения выше |
| https://github.com/microsoft/playwright | dev `playwright-core` 1.65.2, browser automation | Apache-2.0; browser требуется отдельно |
| https://github.com/elalish/manifold | **production** `manifold-3d` 3.5.5, `src/engine` | Apache-2.0; это статус proto-4, не proto-1; не инженерная сертификация |
| https://github.com/mrdoob/three.js | production three 0.187.0, рендер/экспорт | MIT; exporter defaults и потери проверять численно |
| https://github.com/ajv-validator/ajv | production dependency Ajv 8.20.0, offline schema gate | MIT; schema pass не доказывает семантическую совместимость |
| https://github.com/vitest-dev/vitest | dev Vitest 5.1.2, локальные unit suites | MIT; scope/counts фиксировать явно |

Метаданные лицензий сверены по установленным package.json; перед переносом проверять
LICENSE и bundled dependencies выбранной версии. Новые внешние кандидаты проходят
отдельную оценку безопасности, зрелости, лицензии, потребителей и малого эксперимента;
их не устанавливают только из-за попадания в REPOSITORIES-CANDIDATES.md.
