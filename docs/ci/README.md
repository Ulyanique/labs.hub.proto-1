# CI для хаба

Файл `hub-workflow.yml` здесь, а не в `.github/workflows/`, потому что GitHub App,
через который работает эта сессия, не имеет права `workflows`. Это ограничение
прав, а не архитектуры: те же гейты запускаются локально одной командой.

## Подключить в GitHub

```bash
mkdir -p .github/workflows
cp docs/ci/hub-workflow.yml .github/workflows/hub.yml
git add .github/workflows/hub.yml && git commit -m "ci: гейты хаба"
```

Нужен токен или приложение с правами **Workflows: write**.

## Что проверяет каждая ступень

| Шаг | Что ловит |
| --- | --- |
| `npm run doctor` | обзор: число лабораторий, просроченные ревью |
| `npm run validate` | битые ссылки графа, схемы, дубликаты id |
| `npm run check` | каталог расходится с реестром |
| `npm run contrast` | нарушение WCAG AA в токенах (UI-07) |
| `npm test` | правила интерфейса и жизненного цикла паттернов |

Локально всё это = `npm run doctor && npm run validate && npm run check && npm run contrast && npm test`.
