# Taskbar Islands — R&D: свои «Live Activities» в таскбаре Windows 11 на Rust

Дата: 2026-12-15. Целевая система: Windows 11 26H2, build 26300.10248 (машина автора).

---

## 1. Что стоит в системе (проверено на живой машине)

Таскбар — это не «окно с кнопками», а XAML-приложение внутри `explorer.exe`:

```
explorer.exe (PID 26032, именно этот процесс владеет таскбаром;
              второй explorer — это окна проводника)
│
├─ Shell_TrayWnd                      0,1392 → 2560,1440  (главный монитор)
│   ├─ Windows.UI.Composition.DesktopWindowContentBridge  "DesktopWindowXamlSource"
│   │     └─ весь видимый таскбар нарисован тут (системный XAML, Windows.UI.Xaml)
│   ├─ Windows.UI.Core.CoreWindow     "DesktopWindowXamlSource"
│   ├─ Start / TrayNotifyWnd / ReBarWindow32 / MSTaskSwWClass / MSTaskListWClass
│   │     └─ легаси-окна Win10, оставлены для совместимости, ничего не рисуют
├─ Shell_SecondaryTrayWnd  ×2         (3 монитора)
├─ TopLevelWindowForOverflowXamlIsland  (оверфлоу трея)
└─ XamlExplorerHostIslandWindow        (Task Switching)

Ключевые модули в процессе таскбара:
  Taskbar.dll                 C:\Windows\System32
  Taskbar.View.dll  2610.27000  SystemApps\MicrosoftWindows.Client.Core_cw5n1h2txyewy  ← XAML-вью таскбара
  SystemTray.dll    2610.23000  (там же)                                             ← трей/часы
  StartMenu.dll, SearchUx.UI.dll, SnapLayout.dll
  Windows.UI.Xaml.dll           ← системный UWP XAML (на нём таскбар)
  Microsoft.UI.Xaml.dll 3.2     ← WinAppSDK / WinUI 3 тоже уже загружен в explorer!
```

Важный вывод из последней строки: Microsoft уже тащит WinUI 3 в оболочку. Сегодня таскбар на системном XAML, но завтра может переехать. Архитектура обязана это пережить — об этом ниже.

Тулчейн: rustc 1.95 / 1.100, `x86_64-pc-windows-msvc`, Visual Studio есть. Windhawk не установлен (конфликтов пока нет).

---

## 2. Как вообще можно влезть в таскбар — все варианты

| # | Способ | Что даёт | Цена | Вердикт |
|---|--------|----------|------|---------|
| A | **Оверлей**: своё top-level окно поверх таскбара | Рисуем что хотим | Z-order война: клик по таскбару — и он поднимается над нами; не прячется с auto-hide; иконки не раздвигаются | Только как запасной режим |
| B | **Reparent**: своё окно → `SetParent` в `Shell_TrayWnd` + `WS_CHILD` | Окно живёт *внутри* таскбара: двигается/прячется вместе с ним, правильный z-order | Иконки приложений не знают о нас → наложение; кросс-процессный parent склеивает очереди ввода | Так делают Deskband11Lib, ComposeWindowsTaskBar. Рабочий базовый слой |
| C | **XAML Diagnostics (TAP)**: `InitializeXamlDiagnosticsEx` → Windows *сама* грузит нашу DLL в explorer и отдаёт живое XAML-дерево таскбара | Полный доступ к визуальному дереву: читать, менять стили, **вставлять свои элементы** | Нужна своя DLL внутри explorer; ломается при смене имён в дереве | Так работают TranslucentTB и Windhawk Taskbar Styler. **Это наш «вгрызающийся» слой** |
| D | **Хуки функций** `Taskbar.View.dll` по символам из PDB (MS symbol server) + detour | Можно менять поведение (ширина, раскладка), а не только дерево | Самое хрупкое: символы меняются каждые пару билдов | Только точечно, если C не хватит |
| E | Официальные API: Widgets Board (Adaptive Cards), thumbnail toolbar, jump lists | Стабильно | Это не таскбар, это сбоку | Не решает задачу |
| F | Классический DeskBand (`IDeskBand`) | — | В Windows 11 удалён | Мёртв |

---

## 3. Рекомендуемая архитектура: «агент + хост»

Главная идея: **в explorer запускаем минимум кода, а весь UI и логику держим в своём процессе.** Если упадёт наш UI — таскбар живёт. Если упадёт таскбар — мы переподключаемся.

```
┌──────────────────────────── explorer.exe ─────────────────────────────┐
│                                                                       │
│  Taskbar XAML tree (Taskbar.View.dll)                                 │
│   TaskbarFrame                                                        │
│    └ RootGrid                                                         │
│       ├ TaskbarFrameRepeater (иконки приложений)                      │
│       ├ ★ IslandSlot  ← наш пустой Border нужной ширины               │
│       └ SystemTray                                                    │
│                       ▲  таскбар сам раздвигает иконки под слот       │
│  islands_agent.dll (Rust cdylib, маленькая, без GPUI)                 │
│   • TAP: IObjectWithSite → IXamlDiagnostics → IVisualTreeService3     │
│   • находит TaskbarFrame, вставляет/обновляет IslandSlot              │
│   • отдаёт хосту: экранный rect слота, DPI, тему, выравнивание,       │
│     hover/клик таскбара, состояние auto-hide                          │
│   • catch_unwind на каждом входе, panic = тихий откат                 │
└──────────────────────────────┬────────────────────────────────────────┘
                               │ named pipe / shared memory
┌──────────────────────────────┴────────────────────────────────────────┐
│ islands.exe (Rust + GPUI) — хост                                       │
│   • окно GPUI, transparent, без рамки                                  │
│   • SetParent → Shell_TrayWnd (WS_CHILD), позиция = rect слота         │
│   • widgets: Player (SMTC), таймер, сборки CI, что угодно              │
│   • Activity API: внешние программы шлют активности через pipe/CLI     │
│   • flyout-окна (большая карточка по клику) — обычные GPUI popup       │
│   • watchdog: TaskbarCreated → переподключение и повторная инъекция    │
└────────────────────────────────────────────────────────────────────────┘
   автозапуск: Task Scheduler «при входе» (без админа — explorer
   работает с тем же уровнем целостности, что и мы)
```

### Почему именно так, а не «всё в DLL»

Напрашивается сделать всё одной DLL. Агент-DLL будет, но рисовать GPUI *внутри* explorer — плохая идея:

1. **GPUI хочет свой event loop и свои окна.** Он не умеет рисовать в чужую поверхность (SwapChainPanel/DComp-визуал из XAML). Чтобы научить — придётся форкать `gpui_platform_windows`. Это возможно (платформа у GPUI теперь вынесена в отдельный крейт), но это месяцы, а не PoC.
2. **Паника или дедлок в explorer = пропавший таскбар у пользователя.** Чем меньше кода внутри, тем меньше риск.
3. **Обновление виджетов без перезапуска explorer.** Хост можно перезапускать сколько угодно, DLL выгружать сложно.

Слот в XAML решает главную проблему варианта B (наложение на иконки): таскбар сам освобождает место, потому что для него это обычный элемент раскладки. Работает с центрированием, с любым числом иконок, с оверфлоу.

### Почему TAP, а не CreateRemoteThread/SetWindowsHookEx

- Это **документированный** API (`InitializeXamlDiagnosticsEx`, экспорт `Windows.UI.Xaml.dll`, с Windows 10 1703). DLL грузит сама Windows, никаких `WriteProcessMemory` — антивирусы реагируют заметно спокойнее.
- Сразу даёт то, ради чего мы вообще лезем внутрь: XAML-дерево, уведомления о добавлении и удалении элементов, `IInspectable` реальных элементов (через handle → `GetIInspectableFromHandle`).
- Из Rust делается через крейт `windows`: реализуем `IObjectWithSite` + `IVisualTreeServiceCallback2`, экспортируем `DllGetClassObject`.

---

## 4. GPUI: что проверено по документации

Источник: Context7, `/zed-industries/gpui` (актуальная ветка, GPUI теперь живёт в отдельном репозитории, точка входа — `gpui_platform::application()`).

- `WindowBackgroundAppearance::{Transparent, Blurred, MicaBackdrop, MicaAltBackdrop}` — прозрачность есть, Mica есть.
- `TitlebarOptions { appears_transparent: true }` / `titlebar: None` — без рамки.
- `WindowOptions { focus: false, .. }` — окно не забирает фокус (важно для таскбара).
- Есть `WindowKind` с popup/floating окнами (пример `window`) — подходит для flyout'ов.
- Рендер на Windows — DirectX 11.

**Не проверено и проверяется первым PoC:** как GPUI переживёт `SetParent` в чужой процесс. GPUI считает своё окно top-level: координаты, DPI, `WM_NCHITTEST`, активация могут поехать. Если поедут — варианты: (а) маленький патч в форке `gpui_platform_windows` (флаг «child window»), (б) окно остаётся top-level, но `owner` = таскбар + `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`, а z-order синхронизирует агент.

---

## 5. Подводные камни (которые я уже вижу)

| Проблема | Что делаем |
|---|---|
| Кросс-процессный `SetParent` неявно склеивает очереди ввода: если UI-поток хоста завис — таскбар тоже залипает | UI-поток хоста никогда не блокируется; вся работа (SMTC, сеть) — в фоновых тасках. Если хост не отвечает дольше N мс, агент сам отцепляет окно (`SetParent(NULL)`) |
| Обновление Windows поменяло имена в XAML-дереве | Селекторы вынесены в конфиг (как у Windhawk Styler), авто-деградация в режим «reparent + UIA-раскладка» (как Deskband11Lib) |
| Таскбар переедет на WinUI 3 (`Microsoft.UI.Xaml 3.2` уже загружен в explorer) | В агенте делаем абстракцию «XAML-бэкенд»: сейчас один, системный XAML; для WinUI 3 нужен свой вход в diagnostics (не проверял, есть ли он в `Microsoft.UI.Xaml.dll`, проверим при переезде) |
| Windhawk Taskbar Styler / TranslucentTB тоже используют XAML Diagnostics; Styler умеет блокировать чужие сессии | Отдельное имя endpoint, детект конфликтов, понятная ошибка в логе |
| Перезапуск explorer | `RegisterWindowMessage("TaskbarCreated")` в хосте → повторная инъекция |
| Агент уронил explorer | «Safe mode»: если explorer упал в течение 30 с после инъекции, следующий запуск идёт без агента, только оверлей |
| 3 монитора, разные DPI | Слот и окно на каждый `Shell_*TrayWnd`; DPI берём из XAML (`RasterizationScale`) |
| Auto-hide, полноэкранные приложения | Дочернее окно прячется вместе с таскбаром само (бонус варианта B) |
| Антивирусы / SmartScreen | Подписанные бинарники; TAP вместо удалённых потоков |
| Всё это недокументированная внутренняя структура | Да, это хак, и ломаться он будет. Закладываем быстрый цикл «новый билд → дамп дерева → правка селекторов» |

---

## 6. Источник данных для плеера

`Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager` (SMTC) — официальный WinRT API: трек, обложка, позиция, play/pause/next для Spotify, Яндекс Музыки в браузере, YouTube и т.д. В Rust — крейт `windows`, фича `Media_Control`. Этот же источник используют почти все существующие «now playing» виджеты.

---

## 7. План PoC (каждый шаг отвечает на один вопрос «работает или нет»)

```
PoC-0  GPUI-окно → SetParent(Shell_TrayWnd), фиксированная позиция
       ? прозрачность, клики, DPI, hover, не крадёт ли фокус           ~1 день
PoC-1  islands_agent.dll (Rust) через InitializeXamlDiagnosticsEx
       ? грузится ли без регистрации COM, дамп XAML-дерева в лог        ~2 дня
PoC-2  Вставка пустого Border в TaskbarFrame
       ? раздвигаются ли иконки, переживает ли пересборку дерева        ~2 дня
PoC-3  Агент → хост: rect слота по pipe; GPUI-окно точно над слотом
       + SMTC-плеер                                                     ~2 дня
───────────────────────────────── дальше уже продукт ─────────────────
M1     watchdog, перезапуск explorer, safe mode, 3 монитора
M2     Activity API (pipe + CLI: `islands push --id build --progress 40`)
M3     автозапуск (Task Scheduler), инсталлятор, подпись
```

Критерии «PoC пройден»: таскбар ни разу не упал и не залип за час работы; иконки не перекрываются при центрированном выравнивании; после `taskkill /f /im explorer.exe` виджет возвращается сам за < 5 с.

---

### Результат PoC-0 (2026-12-15, крейт `host/`, Rust 1.100.1, gpui 0.3.0)

Работает. GPUI-окно `WindowKind::PopUp` + `Transparent` после `SetParent(Shell_TrayWnd)` и `WS_CHILD`:

- ✓ рисуется внутри таскбара, `GetParent` = `Shell_TrayWnd`
- ✓ прозрачность настоящая: сквозь полупрозрачную капсулу виден родной акрил таскбара (GPUI на Windows рисует через DirectComposition с `WS_EX_NOREDIRECTIONBITMAP`, и это переживает переподчинение в чужой процесс)
- ✓ клик доходит до GPUI-обработчика, состояние меняется, hover-стиль срабатывает
- ✓ окно не стало активным, explorer отвечает
- ~ простой: ~15 мс CPU в секунду в debug-сборке (надо смотреть в release, и выключать перерисовку, когда ничего не меняется)
- ✗ не проверено: настоящий клик мышью (активация и фокус), DPI ≠ 100% на других мониторах, перезапуск explorer, auto-hide

Код встраивания: `host/src/taskbar.rs` (`Taskbar::embed`).

## 8. Принятые решения

| Вопрос | Решение |
|---|---|
| Для кого | Пока для себя, потом релиз. Значит, с первого дня: логи, safe mode, конфиг в файле, никаких захардкоженных путей. Подпись кода и инсталлятор — к релизу |
| Монитор | По умолчанию основной (`Shell_TrayWnd`), в конфиге можно выбрать другой: `monitor = "primary" \| 1 \| 2` |
| Хрупкость после обновлений | Принимаем. Обязателен фолбэк-режим без агента |
| Windhawk / TranslucentTB | Не используются → конфликтов за XAML Diagnostics нет, но детект оставляем ради релиза |
| Всплывашки | Интерактивные (как `PlayerPopup` в Linux-баре): перемотка, громкость, кнопки |
| Настройки | **Никакой иконки в трее.** Фоновый хост без своих окон, кроме островов. Окно настроек открывается ПКМ по острову → «Настройки» или командой `islands settings` и закрывается полностью |
| Кто шлёт активности | Пока не решено. Закладываем именованный pipe со строковым протоколом, как `SocketBus` в Linux-баре |

## 9. Перенос Quickshell-бара (KirDemorgan/dotfiles) на Windows

Что я взял из `home/.config/quickshell/lite`:

```
bar/Island.qml   стеклянная капсула (Glass), radius = height/2, отступы 28, spacing 12
Glass.qml        полупрозрачная заливка + блик сверху + шейдер кромки rim.frag:
                 свет «смотрит» на курсор, кромка загорается при наведении,
                 блик пробегает при hover, вспышка при нажатии; в покое — 0 перерисовок
Theme.qml        акцент из обоев (wall-accent → accent.json, плавный переход 400 мс),
                 тайминги dFast 120 / dBase 200 / dSlow 320 / dExit 140, без отскоков
bar/Media.qml    обложка 22px + «артист — трек» (обрезка 48 симв.)
                 ЛКМ — попап, СКМ — пауза, ПКМ — следующий, колесо — громкость плеера
modals/PlayerPopup.qml  размытая обложка фоном, перемотка, prev/play/next, лайк, громкость
SocketBus.qml    сокет со строковыми командами: toast, modal, dnd, privacy…
bar-layout.json  раскладка модулей по left/center/right для каждого монитора
```

Как это ложится на Windows:

| В Linux-баре | В Windows-версии | Статус |
|---|---|---|
| `cider-ctl` с опросом раз в секунду | **SMTC** (`GlobalSystemMediaTransportControlsSessionManager`): события вместо опроса. Видит Chrome, Edge, Firefox (музыку и видео во вкладках), Spotify и любые плееры, которые регистрируются в SMTC | Официальный API, надёжно |
| Яндекс Музыка | Десктопное приложение регистрируется в SMTC как `ru.yandex.desktop.music`: трек, артист, обложка, пауза работают. Chrome виден как `Chrome` | ✓ Проверено |
| Выбор плеера | Windows переключает «текущую сессию» на другое приложение, как только наше встаёт на паузу. Поэтому остров залипает на последнем показанном плеере, а на другой уходит, только если тот реально играет (`choose_session` в `host/src/media.rs`) | ✓ Проверено |
| Лайк трека | В SMTC лайка нет. Только через API конкретного плеера | Позже, отдельным адаптером |
| Громкость плеера колесом | WASAPI: `IAudioSessionManager2` → сессия процесса, которому принадлежит SMTC-сессия → `ISimpleAudioVolume` | Реально, тот же процесс не всегда (браузер = несколько процессов) |
| Стекло под капсулой (blur от mango) | Под нашим дочерним окном уже лежит родной материал таскбара. Рисуем полупрозрачную заливку, блик и кромку, а размытие даёт сам таскбар | Проверяется в PoC-0 |
| Шейдер кромки `rim.frag` | **У GPUI нет пользовательских шейдеров.** Есть скругления, границы, тени и градиенты. Варианты: (а) приблизить градиентами, (б) добавить в форк GPUI свой примитив (свой HLSL в `gpui_renderer_d3d11`) | Главный дизайнерский риск, решаем после PoC-0 |
| Акцент из обоев | `IDesktopWallpaper::GetWallpaper` → путь к картинке → свой расчёт акцента; запасной вариант — системный акцент `UISettings` | Реально |
| `SocketBus` (unix socket) | `\\.\pipe\islands`, тот же формат строк + CLI `islands send toast "Сборка | готово"` | Реально |
| `bar-layout.json` | `islands.toml` с горячей перезагрузкой: какие острова, в каком порядке, на каком мониторе | Реально |

## 10. Источники

- InitializeXamlDiagnosticsEx — https://learn.microsoft.com/en-us/windows/win32/api/xamlom/nf-xamlom-initializexamldiagnosticsex
- Windhawk Windows 11 Taskbar Styler — https://windhawk.net/mods/windows-11-taskbar-styler (исходник: ramensoftware/windhawk-mods, `windows-11-taskbar-styler.wh.cpp`)
- Taskbar ContentPresenter Injector — https://windhawk.net/mods/taskbar-content-presenter-injector
- Разбор дерева таскбара и вставка своих элементов — https://tightcorner.substack.com/p/reverse-engineering-windows-11s-taskbar
- Deskband11Lib (reparent + раскладка через UIA) — https://github.com/airtaxi/Deskband11Lib
- ComposeWindowsTaskBar (reparent/overlay) — https://github.com/LionZXY/ComposeWindowsTaskBar
- TranslucentTB (инъекция TAP в explorer) — https://github.com/TranslucentTB/TranslucentTB
- GPUI — https://github.com/zed-industries/gpui
- Исходный бар — https://github.com/KirDemorgan/dotfiles (`home/.config/quickshell/lite`)
