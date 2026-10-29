# Labs Hub Desktop (Tauri)

Нативное окно вокруг локального Labs Hub. Tauri запускает `labs-hub` как sidecar и открывает `http://127.0.0.1:4780`.

## Требования

- Windows 10/11 с WebView2 Runtime
- Rust stable MSVC
- Node.js 20+
- Git и curl для GitHub

## Разработка

```powershell
cd desktop
.\dev.ps1
```

## Сборка

```powershell
cd desktop
.\build.ps1
```

Установщики/пакеты появятся в `desktop\src-tauri\target\release\bundle`.

Скрипт `prepare-sidecar.ps1` собирает основной Rust-бинарник и кладёт его в `src-tauri/binaries/labs-hub-<target>.exe`. При выходе из окна sidecar останавливается.

Окно открывается только после готовности собственного sidecar. Если порты 4780/4781 уже заняты старым хабом, оболочка покажет ошибку и не подключится к старой версии. После обновления исходников пересоберите sidecar: `.\dev.ps1` или `.\build.ps1`.
