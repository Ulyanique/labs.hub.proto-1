# standards/ — дословная копия стандарта LABS из Drive

Каталог **не редактируется вручную**. Источник истины — папка `arena.ai/LABS` на Google Drive,
нормативная часть — её подпапка `standards/`. Здесь лежит копия для совместной работы и
автономного доступа агентов (как в proto-1: «в репозиториях хранятся версии для совместной
работы и автономного доступа»).

Правила (наследуются из EXCHANGE.md и PR-14):

1. Копия **дословная**: без правок, сокращений и «улучшений формулировок».
2. Приоритет при конфликте: **LABS → профиль семейства → AGENTS.md конкретного репозитория**.
3. Новая версия стандарта приходит только заменой файлов + обновлением `manifest.json`.
4. `npm run validate` сверяет наличие файлов по `manifest.json`; несовпадение — предупреждение.
   Исходные SHA-256 сохраняются в манифесте как эталон для сверки с Drive.

## Полный состав копии (заполняется при синхронизации)

Документы стандарта v0.5.1 (см. `manifest.json`): README, engineering, keymap, materials, process,
quality, state, ui-ux, viewer, profiles/mat-lab, schemas/lab-material.schema, tokens/*, tools/build.mjs,
и корень папки обмена: shared/{FOUNDATION, INTEROPERABILITY, EXCHANGE, PRACTICES, DECISIONS,
PARTICIPANTS, ROADMAP, IDEAS, SYNC, SYNC-TOOL, UI-UX, URL-STATE, MATERIAL-CONFORMANCE,
REPOSITORIES-USED, REPOSITORIES-CANDIDATES, PROTO4-PRACTICES, BROWSER-TESTING}.

Машинный артефакт стандарта `manifest.json` скопирован ниже частично (только имена файлов)
как **индекс синхронизации**. Хэши не пересчитываются: они принадлежат Drive-версии.
