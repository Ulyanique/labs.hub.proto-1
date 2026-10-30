# Labs Hub Desktop (Tauri)

Нативное окно вокруг локального Labs Hub. Tauri собирает `labs-hub` как sidecar, запускает его на `127.0.0.1:4780` и открывает окно только после готовности сервера. При ошибке запуска приложение показывает сообщение вместо подключения к старой версии. При закрытии Desktop завершается всё дерево процессов sidecar, включая серверы проектов.

## Требования

- Windows 10/11 с WebView2 Runtime
- Rust stable MSVC и Visual Studio Build Tools с C++ linker
- Node.js 20+ и npm
- Git и curl для GitHub-функций

## Разработка

```powershell
cd desktop
.\dev.ps1                         # x64 Windows
.\dev.ps1 -Target aarch64-pc-windows-msvc  # Windows ARM64
```

Режим разработки требует target, совпадающий с архитектурой компьютера: sidecar запускается локально.

## Сборка

```powershell
cd desktop
.\build.ps1
.\build.ps1 -Target aarch64-pc-windows-msvc
```

Оболочка Tauri и sidecar собираются для одной архитектуры. Установщик или пакет появится под `src-tauri\target\<target>\release\bundle`.

`prepare-sidecar.ps1` собирает основной Rust-бинарник с `--locked`, добавляет target через rustup при необходимости и помещает его в `src-tauri/binaries/labs-hub-<target>.exe`. `build.ps1`/`dev.ps1` используют `npm ci` с lock-файлом и завершаются с ошибкой при неудаче любого этапа.

После обновления исходников пересоберите sidecar: `.\dev.ps1` или `.\build.ps1`. Закройте старый Hub перед запуском Desktop, если он уже занимает порты 4780/4781.
