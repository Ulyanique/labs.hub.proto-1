# Архитектура

Один исполняемый файл Rust без crate-зависимостей. UI (`ui/*`) вшивается через `include_str!`.

- `main.rs` — CLI, два TCP listener (hub + изолированные превью), сигналы, lock данных, тикер синхронизации/idle.
- `http.rs` — минимальный HTTP/1.1, session/Origin/Host-проверки, CSP, маршруты API; `no-store` и версионные URL для вшитых ресурсов.
- `build.rs` — SHA-256 отпечаток версии и всех файлов UI: метка в топбаре, `--version`, `/api/health`, `/api/state` и `X-Labs-Build`.
- `app.rs` — состояние и операции над проектами/инстансами; единая точка мутаций.
- `runtime.rs` — планы запуска, установка зависимостей, логи, lifecycle, idle-stop, перезапуск.
- `detect.rs` — определение Node/Python/Rust/Go/… и `labs.hub.json`, общий npm cache, symlink `node_modules`, встроенный static server.
- `git.rs` — GitHub REST через `curl`, AskPass без токена в argv/URL/файле, clone/fetch/ff-only, независимые `git worktree`.
- `proxy.rs` — HTTP/WS reverse proxy под `/preview/{id}/`, переписывание base/Location/Cookie, SPA fallback.
- `secure.rs` — DPAPI (Windows) или файл `0600` (Unix) для PAT.
- `model.rs`, `json.rs`, `util.rs`, `process.rs` — конфигурация, JSON, утилиты, процессы.

## Границы безопасности

1. Hub API требует bootstrap-session и same-Origin; превью живут на отдельном порту/origin и не получают hub CSP/session.
2. Preview CSP использует `sandbox allow-scripts allow-same-origin`, поэтому код прототипа не может читать DOM/хранилище хаба.
3. PAT никогда не попадает в URL, аргументы процессов, логи или ответы API. На Windows шифруется DPAPI текущего пользователя.
4. Статический сервер и прокси проверяют путь; обход `../` отклоняется.
5. Синхронизация пропускает запущенные, грязные и разошедшиеся worktree; удаление проекта не удаляет исходники.

Подробности запуска и манифеста — в [README](../README.md).
