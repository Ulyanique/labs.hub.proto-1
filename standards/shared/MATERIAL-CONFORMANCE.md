# LABS — сведение нормативных профилей: первый общий material contract kit

Редакция `labs.material-conformance/1`, 2026-12-03. База proto-4 до задачи —
`bb9b60f`; источник proto-3 — **f9537fa61b17c107b2efb9100ec9921b524256ed**:
https://github.com/Ulyanique/parts.lab.proto-3/tree/f9537fa61b17c107b2efb9100ec9921b524256ed/standards

Прочитаны README/materials/state/viewer/UI-UX/keymap/schema нормативного кандидата
LABS **0.3.0** proto-3, исходный `src/catalog/labMaterial.ts`, tests и materials.json.
Source date 2026-12-04 сохранена как метка исходных документов. Номер 0.3.0 не означает
принятие всего пакета другими проектами. Изменяется одна общая машинная граница,
не весь UI и не геометрические соглашения.

## Что сведено сейчас

`standards/schemas/material.schema.json` proto-4 теперь **побайтно совпадает** с
`standards/schemas/lab-material.schema.json` указанного proto-3 snapshot.
SHA256: `aab2cadc69281feed7e0547b6dc89214f05a2f356ff884b67ef107009249e731`.
Разница с прежней схемой proto-4: регистрация `parts-lab.proto-3/material`, закрытая
проверка его native document (+ optional `uv`) и описание. Старые MaterialDef
proto-4 и `lab.material/1` сохранены; graph dialects не переименованы.

Новый reader proto-4 может **архивировать** foreign native-3 после schema/budgets/
security проверки, сохраняя данные. Он не выдаёт его за свой MaterialDef:
`unpackPartsMaterial` отказывает, graph bridge отказывает; автоматического переноса
в UI/каталог, инженерную плотность, UV или массу нет. Старый reader с закрытым
реестром вправе отказать новому зарегистрированному dialect — нужен upgrade reader,
а не тихая подмена dialect. Всю схему native-3 нельзя использовать для native-4:
там различаются micro shorthand, family, sheen и uv.

## Contract kit и этапы проверки

В proto-4: `standards/conformance/material-v1/`:

- `suite.json` — **40** именованных positive/negative/security/budget cases с явными
  ожидаемыми результатами по этапам; oversized строки строятся recipe, не хранятся в Git.
- `parts3-zinc.json` — фактический экспорт `toLabMaterial('zinc', ...)` из pinned
  materials.json proto-3, с исходным revision. В optional replay он генерируется заново
  и сравнивается, а не выдается за выдуманный совместимый preset.
- `provenance.json` — точный source SHA, hashes source/schema/catalog/docs/LICENSE,
  закреплённая peer dependency Zod 4.6.7; `LICENSE.proto3` сохраняет MIT attribution.
- `observed-proto3.json` — реально полученный CPU-отчёт двух реализаций на одном suite;
  содержит hashes локального parser/schema/suite. Это историческое evidence, не
  обещание, что текущий HEAD соседа всё ещё ведёт себя так же.

| Этап | Что означает PASS | Чего не означает |
|---|---|---|
| schema | JSON соответствует общей structural Draft-07 schema | Нет import budget, unsafe-key guard, ordered-film или native metadata equality |
| archive4 | parseMaterialPackage: envelope/schema/bounded JSON/film guard | Нет foreign native adaptation, исполнения graph или semantic equality всех секций |
| native4 | unpackPartsMaterial: только собственный dialect + native/portable equality | Нельзя распаковать native-3 или graph как наш MaterialDef |
| import3 | Реальный parseLabMaterial pinned proto-3 принимает как материал | Может взять только appearance с losses; есть gaps ниже, не visual parity |

Один и тот же результат не навязывается разным операциям. Например, opaque graph
без appearance архивируется в proto-4, но не применяется proto-3. Appearance-only
не получает выдуманной density. PASS отчёта означает **совпадение с явными stage
expectations**, включая известные ограничения, а не «всё полностью совместимо».

## Что выявлено на реальном proto-3 API

Все 40 cases дали ожидаемые результаты на обоих CPU-API. При этом шесть cases
помечены `divergence` и остаются видимыми:

- `native4-extra-field`: JSON Schema и наш parser отклоняют неизвестное поле
  MaterialDef4; peer API принимает foreign native как opaque и использует appearance.
  Если peer обещает полную schema validation перед import, это пробел API/schema.
- `native4-density-conflict`, `native4-name-conflict`, `native4-coat-conflict`:
  наш native4 adapter отказывает; peer применяет portable секции, не сравнивая с
  foreign native. Это разные уровни доверия; импорт не доказывает согласованность.
- `native3-coat-conflict`: peer native3 adapter не сравнивает optional PBR clearcoat
  с native; import возвращает успех. Требуется отдельное исправление у владельца.
- `native3-missing-portable`: peer native3 API допускает отсутствие appearance и
  engineering, хотя его JSON Schema требует обе секции. Требуется согласование API/schema.

Также `film-reversed` показывает обязательность runtime semantic gate поверх schema;
unsafe keys/non-finite/depth/items/UTF8 budgets проверяются отдельно. Наш archive API
не объявляется native3 semantic validator только потому, что он принял envelope.
Ошибки peer не «исправлены» изменением ожиданий на универсальный PASS и не перенесены
в наш unpack. Исходники соседнего репозитория не менялись.

## Воспроизведение

Из корня proto-4, offline после npm ci:

```bash
npm run standards:material
npm test -- src/interop/__tests__/materialConformance.test.ts
```

Первая команда исполняет **локальные** schema/archive/native stages; `peer.executed`
равен false. Unit gate проверяет, что сохранённое peer evidence соответствует hashes
suite/schema/parser. Это не повторный запуск peer.

Для явного повторного запуска чужой реализации (нужны GitHub/npm; сначала прочитать
исходники, MIT и зависимости; код исполняется только по этому явному флагу):

```bash
mkdir -p out/labs-conformance/proto3
curl -L --fail https://codeload.github.com/Ulyanique/parts.lab.proto-3/tar.gz/f9537fa61b17c107b2efb9100ec9921b524256ed -o out/labs-conformance/proto3.tar.gz
tar -xzf out/labs-conformance/proto3.tar.gz --strip-components=1 -C out/labs-conformance/proto3
npm install --prefix out/labs-conformance --no-save --no-package-lock zod@4.6.7
npm run standards:material -- --peer-dir out/labs-conformance/proto3
```

Optional runner проверяет pinned hashes и версию Zod **перед импортом source code**,
повторно генерирует реальный zinc fixture и прогоняет тот же suite через parseLabMaterial.
Не исполняет код из material payload; не загружает ничего во время обычного verify.
Не запускались полный тестовый набор, UI/GPU самого proto-3. Это две реализации,
проверенные здесь, **не два независимо подтвердивших adoption потребителя**.

## Карта оставшегося сведения (не молчаливая миграция)

| Область proto-3 0.3.0 | Proto-4 | Решение / следующий безопасный шаг |
|---|---|---|
| MT-10…15 material envelope | Общая byte-identical schema + 40-case kit | Один источник схемы уже возможен; peer API gaps закрыть отдельно и прогнать тот же suite у соседа |
| PR-14…17 обмен, канон, реестры, идеи | docs/labs + read-only three-way planner | Общая цель совпадает; paths/receipts разные, не затирать чужие документы |
| PR-04/приоритет пакета | Общие конфликты требуют явного решения | Не вводить автоматически «строже/новее побеждает»; source candidate не утверждает своё верховенство здесь |
| UI tokens/DTCG, две темы, radius2/control24 | lab.ui-tokens/1, radius0/control26, partial UI profile | Нужны semantic mapping и тесты contrast/focus; не менять палитру/все классы ради копии папки |
| Keymap UI-40 | Часть действий/клавиш уже есть | Сначала capability/action map, затем keyboard fixtures; не объявлять нереализованные section/bbox готовыми |
| ST-01 hash URL + legacy readers | Стабильный query URL ?part/p./m. | Общий reader/precedence/migration fixtures; старые ссылки не ломать и не переписывать молча |
| VW-02 internal Y-up, CAD Z-up | Stage/engine Z-up; собственные export transforms | Согласовать boundary units/axes тестами; не вращать всю сцену для совпадения внутренней реализации |
| ST-22 generic ≤5MB vs material ≤500KB | material 500000 UTF8 bytes/depth48/items50000 | Специфичный material budget сохраняется; не ослаблять его общим верхним пределом |
| QA visual smoke | Production Worker/WebGL/GLB/responsive tests | Общая evidence vocabulary; smoke не pixel-diff/WCAG/реальные GPU |

Вклад в LABS-011 и LABS-002 — воспроизводимые fixtures/CLI вместо обещаний;
LABS-014 — первый сведённый контракт, не завершённое слияние трёх стандартов.
Следующий приоритет: передать kit и список API gaps proto-3 для независимого replay,
затем применить тот же подход к URL reader и semantic UI tokens. Массовое копирование
всей нормативной папки и обновление соседних веток этой задачей не выполнялись.
