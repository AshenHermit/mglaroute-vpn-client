# Linux platform support — дизайн

Дата: 2026-12-04. Статус: **approved** (оператор подтвердил 2026-12-04).

## Intent / why

Клиент сейчас собирается и работает только на Windows. Нужно добавить Linux
x86_64 как полноценную платформу сборки и запуска: тот же набор функций, что на
Windows, кроме anti-DPI.

## Goals

1. Linux x86_64 desktop (AppImage) собирается той же цепочкой `pnpm installer:build`.
2. Подключение/отключение через системный прокси Linux без root: переменные
   окружения + `gsettings` (GNOME).
3. Восстановление прежнего состояния прокси при disconnect / падении / старте.
4. Никаких осиротевших xray-процессов: Linux-механизм через `PR_SET_PDEATHSIG`
   и скан `/proc` на старте.
5. CI: Linux-джобы тестов и релиза рядом с Windows.

## Non-goals

- ARM64 / другие архитектуры Linux.
- TUN-режим на Linux.
- Anti-DPI на Linux: команды возвращают `unsupported`, как и на Windows.
- Прокси в KDE/GNOME через D-Bus API, PAC-проксирование, `/etc/environment`.
- Правка окружения уже запущенных процессов (невозможно без root) — переменные
  окружения применяются к новым процессам и к дочерним процессам клиента.

## Constraints

- Прокси Linux: `http_proxy`/`https_proxy`/`all_proxy` + `no_proxy` для новых
  процессов; `gsettings set org.gnome.system.proxy ...` для GNOME-приложений.
  `gsettings` может отсутствовать — это не ошибка, только env-часть.
- Формат `no_proxy`: hostname-суффиксы и CIDR (`localhost,127.0.0.1,.local`),
  **не** WinInet-wildcard формат (`127.*`). Отдельная константа.
- Состояние до подключения сохраняется в `proxy_previous.json` (тот же файл и
  формат, что на Windows): `Direct` / `Pac(url)` / `Manual { server, override_list }`.
- Tauri Linux требует `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`,
  `libayatana-appindicator3-dev`, `librsvg2-dev`; проверено в среде разработки
  (webkit2gtk-4.1 2.50.6, gtk+-3.0 3.24.38).
- Иконки: AppImage нужны PNG (`32x32.png`, `128x128.png`, `128x128@2x.png`,
  `icon.png`); сейчас в репозитории только `icon.ico`.
- Бинарники xray для Linux берутся из тех же GitHub Releases (`Xray-linux-64.zip`,
  triple `x86_64-unknown-linux-gnu`); `scripts/xray-assets.mjs` уже это умеет.
- anti-DPI ассеты (`winws2.exe`, WinDivert) — Windows-only; на Linux не
  скачиваются и не проверяются.
- Updater: тот же endpoint `latest.json`; Linux-артефакт публикуется в тот же
  релиз.

## Approach

### Прокси

Новый `platform/proxy_linux.rs` реализует существующий трейт `ProxyBackend`.
`apply(port, exclusions)`:
1. Снять текущее состояние (`Direct`/`Manual`) и сохранить в `proxy_previous.json`
   через `persist_previous` (однократно, через `CaptureGate`).
2. Записать `Manual { server: 127.0.0.1:port, override_list: <no_proxy строка> }`.
3. Выставить `gsettings set org.gnome.system.proxy mode 'manual'` +
   `org.gnome.system.proxy.http host/port` (и `https`); при отсутствии
   `gsettings` — тихо пропустить.

`restore(previous)`: вернуть gsettings в `mode 'none'` либо в записанные
host/port; удалить `proxy_previous.json`; сбросить `CaptureGate`.

Выбор бэкенда — на этапе компиляции в `commands/mod.rs::bootstrap`:
`#[cfg(windows)] WindowsProxy`, `#[cfg(target_os = "linux")] LinuxProxy`,
иначе `Unsupported`-заглушка.

### Осиротевшие процессы

Linux не имеет Job Object. `core/job.rs` получает Linux-ветку:
- `JobHandle::create()` — no-op, как сейчас.
- При спавне xray в дочернем процессе выставляется `prctl(PR_SET_PDEATHSIG,
  SIGKILL)` — ядро убивает ядро xray при смерти клиента.
- `reap_orphans` на старте сканирует `/proc/<pid>/cmdline`, отбирает процессы с
  argv[0] basename `xray` и аргументом `-c <config>` внутри `%TEMP%`-подобного
  каталога клиента, и шлёт `SIGKILL`.

### Сборка

- `scripts/fetch-xray.mjs`: проверка anti-DPI ассетов — только на `win32`.
- `package.json`: `binaries:fetch` вызывает `stage-antiddpi.mjs` только на Windows.
- `installer:build` получает Linux-вариант с `--bundles appimage`.
- Иконки PNG добавляются в `bundle.icon`.

### CI

- `ci.yml`: `test-js` и `test-rust` дублируются матрицей `os: [windows-latest,
  ubuntu-22.04]`; `smoke-release` — тоже (Linux ставит системные зависимости
  Tauri).
- `release.yml`: второй job `release-linux` на `ubuntu-22.04`, `--bundles
  appimage`, тот же тег и secrets.

## Risks

- `gsettings` есть только в GNOME/GTK-окружениях. В KDE/XFCE/headless системный
  прокси приложений не меняется; env-переменные работают только для новых
  процессов. Это ограничение фиксируется в AGENTS.md.
- Окружение текущей оболочки (включая уже запущенные приложения) не меняется —
  переменные применяются только к дочерним процессам и новым сессиям.
- AppImage tray требует `libayatana-appindicator3-1` в системе пользователя.
- `ci-config.test.mjs` жёстко проверяет ровно 3 `timeout-minutes:` — при
  добавлении матрицы/джоб тест нужно обновить.
- `release-config.test.mjs` проверяет `windows-latest` и `--bundles nsis` —
  дополняется Linux-ожиданиями, существующие проверки сохраняются.
