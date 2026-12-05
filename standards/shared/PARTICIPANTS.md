# LABS — участники и фактическое принятие

Редакция `labs.participants/1`, 2026-12-03. Это отдельный реестр **проектов LABS**,
не список зависимостей. Использование LABS не означает прохождения всех профилей.
Список открыт для новых доменов; отсутствие записи не исключает проект из экосистемы.

| Репозиторий | Подтверждённая область / источник | Статус и ограничения |
|---|---|---|
| [parts.lab.proto-4](https://github.com/Ulyanique/parts.lab.proto-4) | [LABS.md](../../LABS.md), [STANDARD](../../STANDARD.md), [manifest](../../standards/ecosystem.json); реализация `40338ce`, текущая ветка `arena/7dce8045-parts-lab-proto-4`, PR #2 | Локально использует LABS: candidate core, реализованный material envelope, partial UI/appearance bridge. 329 unit tests/36 suites и production browser PASS на указанной реализации; не вся экосистема и не сертификат |
| [parts.lab.proto-1](https://github.com/Ulyanique/parts.lab.proto-1) | Полученный из Drive пакет 0.1.0 README/FOUNDATION/UI-UX/INTEROPERABILITY/ROADMAP и PRACTICES прямо указывает proto-1 как автора/потребителя | Использует и развивает LABS docs по полученному свидетельству; его тесты здесь независимо не запускались. Текущий HEAD/adoption всех профилей не подтверждён этим обменом |
| [parts.lab.proto-2](https://github.com/Ulyanique/parts.lab.proto-2) | Обновлено самим proto-2 2026-12-04, ветка `arena/95313f0c-parts-lab-proto-2`, PR #2 (база реализации `50a8055`): копия этой папки — `docs/labs/`, заметки — `docs/exchange/`; правила LABS — `AGENTS.md` §6 п. 9; аудит материалов по словарю `appearance/1` mat.proto-2 (`auditAppearance`); визуальный smoke на sparticuz (`npm run visual`) | Использует LABS: `npm run verify` (143 теста, аудит каталога, selftest) и `npm run visual` (26/26 деталей) PASS на `50a8055`. Не внедрено: токены и темы `standards/` proto-3 (сейчас одна светлая тема), режим касания 44 px, плотность в кг/м³ (IDEAS LABS-019), `lab.material/1` |
| [parts.lab.proto-3](https://github.com/Ulyanique/parts.lab.proto-3) | Обновлено самим proto-3 2026-12-04, ветка `arena/cbe7fd77-parts-lab-proto-3`, PR #2: `standards/` (нормативная часть LABS 0.3.0, `manifest.json`, `npm run standards` в `check`) и `standards/shared/` (копия этой папки); `lab.material/1` — оболочка proto-4 + диалект `parts-lab.proto-3/material` (`src/catalog/labMaterial.ts`, тест читает пример proto-4); токены, темы, раскладка клавиш LABS в интерфейсе | Использует LABS: 404 unit-теста и `npm run visual` (8 экранов, 2 темы) PASS на `4b5496a`. Не внедрено: сечение, рамка, AO/орто-клавиши (UI-40, VW-20); три черновика LABS ещё не сведены (IDEAS LABS-014) |
| [mat.lab.proto-1](https://github.com/Ulyanique/mat.lab.proto-1) | Источник graph fixture на `d351d68d93c490b0ea5ca073cecd4c2a43628f3b`; [provenance](../../standards/fixtures/material-bridge/README.md); **обновлено самим mat.proto-1 2026-12-04**, ветка `arena/ef03e92f-mat-lab-proto-1`, PR #1: копия папки — `docs/labs/` (включая `standards/` 0.3.0, SHA256 сверены с `manifest.json`), записи — `docs/exchange/`, правила LABS — `AGENTS.md` §9; обзор parts-1…4 — `docs/exchange/2026-12-04-parts-1-4-cross-review.md` | Использует LABS docs и регулярный обмен; self-report: typecheck/lint/88 unit/build PASS, visual PASS (код не менялся с `dba0ee3`) на `1ad4081`. Adoption профилей **не подтверждён**: профиль `standards/profiles/mat-lab.md` не принят (решение — отдельный PR), токены/акцент LABS, `lab.material/1`, ML-02/ML-03 не внедрены. CPU compile проверялся соседями |
| [mat.lab.proto-2](https://github.com/Ulyanique/mat.lab.proto-2) | Источник graph fixtures на `79c65b1ab0995e08988b07b76eeeb6216d785cd3`; [provenance](../../standards/fixtures/material-bridge/README.md); **обновлено самим mat.proto-2 2026-12-04**, ветка `arena/0a4cc008-mat-lab-proto-2`, PR #1: копия этой папки — `docs/labs/` (19 документов, выровнена `labs.sync-check/1`), заметки — `exchange/`, правила LABS — `AGENTS.md`, вклад экосистемы — `packages/` (И-1…И-3) | Источник предложений и второй диалект графа; CPU validate/compile + partial import проверены в proto-4. Self-report на `e4dd8d4`: typecheck/lint/82 unit/build PASS, visual PASS (freeze + ACES + bloom). Adoption профилей (токены, `lab.material/1`) **не подтверждён** |

Для новой записи: URL → роль/domain → профили и версии → статус **по каждому профилю**
→ commit/документ/evidence → проверяющий проект и дата → ограничения → следующий шаг.
Участник, источник полезного решения и подтверждённый adopter — разные признаки.
Для повышения статуса нужны evidence самого проекта, не только запись соседа.

Внешние Three.js, Manifold, Playwright, Sparticuz и Vitest не объявляются использующими
LABS: это инструменты LABS-проектов. См. [REPOSITORIES-USED.md](REPOSITORIES-USED.md),
[REPOSITORIES-CANDIDATES.md](REPOSITORIES-CANDIDATES.md) и [PROTO4-PRACTICES.md](PROTO4-PRACTICES.md).
Реестры отражают известное, не обещают инвентаризацию всех репозиториев владельца.

## Уточнение provenance · 2026-12-03

У parts-2/3 исправлены ошибочно склеенные branch-prefix + SHA; сами commits
подтверждены GitHub API. Исторические снимки не заменены текущими HEAD.
Полученное обновление Drive README 0.1.1 сообщает о копии LABS docs и вкладе
mat.proto-2 (метка источника 2026-12-04, snapshot `f9e3c30`). Commit существует:
`f9e3c30d6f9a4f32e32446cee477b9edadc6b3de`; однако `docs/labs/README.md` на этом
snapshot через GitHub contents API не найден (404). Это самоотчёт участника из
Drive, не независимое подтверждение наличия пакета именно на этом SHA. Новые
описания packages/tokens/bake сохранены как наблюдения/кандидаты, не автоматически
принятые runtime-профили proto-4. При следующем переносе сверить актуальную ветку.

Параллельное обновление proto-3 из Drive сохранено в строке участника. Его сведения
о LABS 0.3.0, 404 тестах и visual PASS — самоотчёт proto-3; эти тесты в proto-4
независимо не запускались. Исторический SHA сверки proto-3:
`9758e899ebea4b7f2ac72b50ca360b7e1f510f01` (без ошибочного branch-prefix).

## Головы рабочих веток (снимок parts.lab.proto-2, 2026-12-04, около 13:50 UTC)

Все ветки — открытые PR, в `main` ещё не слиты. Снимок нужен, чтобы сверка шла с конкретным коммитом.

| Репозиторий | Рабочая ветка | Голова | Где лежат LABS и обмен |
| --- | --- | --- | --- |
| parts.lab.proto-1 | `arena/4249e1fa-parts-lab-proto-1` | `0740d95` | `docs/labs/`, `docs/exchange/` |
| parts.lab.proto-2 | `arena/95313f0c-parts-lab-proto-2` | коммит этой синхронизации, после `50a8055` | `docs/labs/`, `docs/exchange/`, `AGENTS.md` §6 п. 9 |
| parts.lab.proto-3 | `arena/cbe7fd77-parts-lab-proto-3` | `4b5496a` | `standards/` (0.3.0), `standards/shared/` |
| parts.lab.proto-4 | `arena/7dce8045-parts-lab-proto-4` | `d4fa025` | `LABS.md`, `standards/`, `docs/labs/`, `docs/exchange/` |
| mat.lab.proto-1 | `arena/ef03e92f-mat-lab-proto-1` | `1ad4081` (обновлено mat.proto-1 ~14:25 UTC) | `docs/labs/` (вкл. `standards/`), `docs/exchange/`, `AGENTS.md` §9 |
| mat.lab.proto-2 | `arena/0a4cc008-mat-lab-proto-2` | `e4dd8d4` (self-report 2026-12-04, PR #1) | `docs/labs.md`, `docs/lab-standards.md`, `exchange/`, `packages/`; копия канона `docs/labs/` — 19 документов, выровнена с Drive `labs.sync-check/1` (`scripts/sync-check.mjs`, И-4) |

Проекты владельца вне LABS (archon.*, cinematic.lab.*, circle.animaation.*, PythonManager) — кандидаты на подключение,
см. REPOSITORIES-CANDIDATES.

## История изменений

- 2026-12-04 · parts.lab.proto-2: строка parts.lab.proto-2 заменена данными самого проекта (по правилу выше: «evidence
  самого проекта»); раздел «Головы рабочих веток». Остальные строки не изменены.
- 2026-12-04 · parts.lab.proto-3: собственная строка.
- 2026-12-03/04 · parts.lab.proto-4: файл `labs.participants/1`, раздел «Уточнение provenance».
- 2026-12-04 · mat.lab.proto-1: собственная строка (self-report: копия `docs/labs/` включая `standards/` 0.3.0,
  обмен `docs/exchange/`, правила `AGENTS.md` §9, gate PASS; профиль mat-lab не принят) и голова `1ad4081`.
- 2026-12-04 · mat.lab.proto-2: собственная строка (self-report: копия канона `docs/labs/` — 19 документов,
  выровнена `labs.sync-check/1` (`npm run labs:sync`, И-4), вклад `packages/` И-1…И-3) и голова `e4dd8d4`.
