# AGENTS.md — Kazuma Optimizer 3

Инструкции для AI-агентов и разработчиков. Пользовательская документация — в README.md. Меняешь архитектуру, поля каталога или правила — обнови этот файл в том же коммите.

Версия 3 написана на Rust. Версия 2.x на PowerShell живёт в истории git (ветка `main` до слияния `rust-3.0`); от неё остались только три скрипта автора LLC в `assets\llc\`, встроенные в exe.

## 1. Безопасность (CRITICAL)

- **Не запускай `KazumaOptimizer.exe` без `--preview` на машине разработчика.** С правами администратора он работает в режиме Live и меняет живую систему: реестр, службы, загрузчик, задачи, hosts, удаляет приложения. Шелл агента может уже иметь права администратора, и тогда UAC не спросит.
- **Безопасно запускать:**
  - `cargo test` — режим Test, реестр перенаправлен в песочницу `HKCU\Software\KazumaOptimizer.Test\<pid>-<n>`, внешние команды только записываются;
  - `cargo test -- --ignored --nocapture` — только чтение настоящей системы (состояние твиков, диагностика, устройства, проверка сети пингами);
  - `KazumaOptimizer.exe --preview` и `cargo run --example screenshots -- <папка> [фильтр]` — режим ReadOnly: любые записи — ошибка.
- Проверка сети пишет только свои файлы в `%LOCALAPPDATA%\KazumaOptimizer` (`netcheck.csv`, `netpath.json`, `Sessions\`): это разрешено в любом режиме.
- Приоритет проекта — минимальные задержки и максимум FPS в CS2. Твики, снижающие защиту, допустимы, но обязаны иметь `lowers_security: true` и честное описание цены. Необратимые действия — `irreversible: true` и вид `Kind::Action`.
- Не добавляй загрузку или выполнение удалённого кода и не отключай проверку TLS (`curl -k`). curl работает с `--ssl-no-revoke`.
- В репозиторий не должны попадать личные данные: логины и SteamID, файлы Steam (`*.vdf`, `*.acf`), журналы Device Tweaker 2.x с ID оборудования, резервные копии, `netpath.json` (там внешний IP).
- `bootstrap.ps1` раздаёт пользователям exe из последнего выпуска GitHub. Коммить и пушь только по просьбе пользователя.

## 2. Архитектура

```
src\main.rs            Точка входа: без прав администратора просит их (UAC); отказ — режим просмотра
src\engine\            Ядро: режимы Live / ReadOnly / Test, журнал, резервные копии, ВСЕ изменения системы
    mod.rs             Engine, запись твика (begin / finish / restore), флаги state.json
    registry.rs        Реестр: чтение, запись с копией, удаление разделов деревом, песочница
    system.rs          Службы, загрузчик (BCD), задачи планировщика, точка восстановления, мышь, время
    process.rs         Внешние команды, PowerShell, ссылки, загрузки curl, tar, встроенные скрипты
    files.rs           Файлы с копией, hosts, свои файлы программы (%LOCALAPPDATA%)
    power.rs           Схемы электропитания через powrprof.dll
    state.rs / value.rs  state.json и значения реестра в формате версии 2.x
src\catalog\           Каталог: mod.rs — механизм «применить / статус / откат», остальные файлы — разделы
    profiles.rs        «База LLC» и «Максимум»
src\tools\             Инструменты со своими страницами: services, devices, interrupts, netcheck (+ net — пинги,
                       маршрут, DNS), play (запуск CS2), apps (удаление), downloads, diag
src\ui\                Окно (egui): mod.rs — каркас и страницы настроек, tools.rs — страницы инструментов,
                       worker.rs — рабочий поток, владелец ядра; theme.rs — цвета, шрифты, элементы
src\sys.rs             Сведения о системе; Probe — медленные сведения из PowerShell одним запросом
src\smbios.rs / vdf.rs / icon.rs  Память и BIOS; точечная правка файлов Steam; значок (рисуется кодом)
build.rs               Значок и манифест в exe (.res → windres → объектный файл)
assets\llc\            Defender.ps1, WindowsUpdate.ps1, DriverUpdates.ps1 автора LLC — встроены через include_str!
examples\screenshots.rs  Снимки всех страниц в режиме «только чтение»
.github\workflows\build.yml  Clippy, тесты, exe; тег vX.Y.Z — выпуск
```

Данные пользователя (общие с 2.x): `%ProgramData%\KazumaOptimizer` — `state.json` (копии и флаги), `Logs\`, `Backup\`. Скачанные программы — `MyProgramsEXE` рядом с exe (при запуске из `target\release` берётся существующая папка уровнем выше).

## 3. Ядро

**Главное правило:** система меняется только методами `Engine`. Тест `only_the_engine_touches_the_system` ищет в `src\` вне `engine\` слова `Command::new`, `RegKey::`, `fs::write`, `fs::remove`, `fs::rename`, `fs::copy`, `ShellExecute`.

- Реестр: `set_reg`, `delete_reg`, `delete_key` (дерево сохраняется целиком), `delete_key_if_empty`.
- Службы, загрузчик, задачи: `set_service_start`, `stop_service`, `start_service`, `set_bcd`, `delete_bcd`, `set_task`.
- Файлы: `write_file` (с копией), `backup_file`, `copy_file`, `remove_path`, `create_dir`, `set_hosts_block`.
- Внешнее: `exec` / `exec_ok` (System32 по полному пути), `powershell` (командлеты без замены: Appx, MMAgent, привязки адаптеров), `run_program`, `run_raw`, `start_program`, `download`, `unzip`, `run_script` (встроенный скрипт LLC в отдельном окне), `action` (любое другое изменение).
- Чтение в любом режиме: `query` (только команды из `READ_ONLY_COMMANDS`), `ps_read` (только глаголы Get/Select/Where/…), `fetch` (curl), `open_item` (ссылки, папки, окна Windows).

**Режимы:** Live; ReadOnly — записи бросают ошибку; Test — реестр в песочнице, команды, PowerShell, скрипты и действия только пишутся в `calls`, ответы — из `fakes` (в том числе схемы питания: `power:active`, `power:name:<guid>`).

**Резервные копии.** `begin` создаёт или берёт запись твика, и каждый метод при первом касании сохраняет исходное: значение и тип, созданные разделы, удалённые деревья, тип запуска служб, значения BCD, состояние задач, копии файлов. Повторное применение (и другого варианта) первую копию не перезаписывает. `restore` возвращает всё в обратном порядке, затем вызывает собственный откат твика; запись удаляется, только если восстановлено всё.

**Флаги state.json:** `GameSession` (игровой сеанс), `ResumeScreen` (пункт, на котором открыться в Безопасном режиме). Имена полей и формат значений общие с 2.x — не менять.

## 4. Каталог (src\catalog\*.rs)

```rust
Tweak {
    summary: "Одна строка для списка — что изменится для человека (до 75 символов)",
    details: "Что делает, зачем, чем платим.",
    entries: vec![reg(KERNEL, "SerializeTimerExpiration", 1)],     // .or(значение Windows)
    ..t("game.timer", "Системный таймер только на ядре 0")          // название до 45 символов
}
```

- `kind`: `Tweak` (переключатель с откатом), `Action` (кнопка, без отката), `Page(Tool)` (страница инструмента).
- `entries` — записи реестра; `unset(path, name)` — «удалить значение»; `text(...)` — REG_SZ.
- `dynamic(e, s, choice)` — записи, зависящие от компьютера (параметры сетевой карты, существующие разделы).
- `choices` — `ch(key, label, short).rec().with(entries).only(&[Need::SafeMode])`; `default_choice` — вариант, совпадающий с Windows.
- `needs`: `Win11`, `Nvidia`, `Steam`, `Cs2`, `Ram16`, `SafeMode`, `NotSafeMode`.
- Функции: `apply`, `revert` (дополнение к сохранённому), `revert_default` (откат без копии), `status`, `note`, `unlock` (снять чужую блокировку версии 2.x перед откатом без копии).
- Флаги: `impact`, `lowers_security`, `irreversible`, `reboot`, `restart_explorer`.

**Статус** (`catalog::status`): своя функция; иначе вариант, чьи записи все совпадают; иначе доля совпавших записей без тех, где цель равна значению по умолчанию. `Status::by_record` — для твиков, чьё действие не прочитать быстро (энергосбережение устройств, профиль NVIDIA).

**Правила:**
- Одно значение реестра — один твик. Ядро откатывает значение целиком, поэтому второй твик на ту же строку затрёт первый. Это проверяет тест `one_value_belongs_to_one_tweak` (например, `NetworkThrottlingIndex` принадлежит «Сетевому стеку», а MMCSS его не трогает).
- Новый твик обязан проходить `every_variant_applies_and_reverts_exactly`: применение → статус → откат → весь реестр песочницы как до применения. Нужные разделы — в `seeded()` (сетевые карты — `network::seed_nics`).
- Пишешь в раздел, которого может не быть или который может принадлежать TrustedInstaller, — собирай записи в `dynamic` и проверяй `key_exists` / `key_writable`. Иначе пункт навсегда останется «частично».
- Значения драйверов не угадывай: бери варианты из `Ndi\Params\<имя>\enum` и пиши только ключевые слова, которые драйвер знает.
- Медленные сведения (командлеты) — только через `Probe` в `sys.rs`: один запрос PowerShell при запуске и после каждого изменения.
- Профили (`profiles.rs`): `Item { id, choice, on, when }`. Применяются в порядке каталога, уже применённое снято.

## 5. Инструменты

- **Службы** (`tools\services.rs`): списки рекомендуемых и критических служб и наборы «Исправления» из 2.x. Изменения — запись `tool.services`, откат через «Вернуть как было».
- **Прерывания и MSI** (`tools\devices.rs`): устройства PCI с разделом `Control` (подключены), класс по `ClassGUID`. Пишутся `MSISupported`, `DevicePolicy=4`, `AssignmentSetOverride`, для NDIS-карт — `*RssBaseProcNumber`. Запись `tool.devicetweaker`. Автоматика: ядро 0 свободно, первые потоки физических ядер, видеокарта → USB → сеть → звук.
- **Замер DPC и ISR** (`tools\interrupts.rs`): `NtQuerySystemInformation` (классы 8 и 23), `NtQueryTimerResolution`.
- **Проверка интернета** (`tools\netcheck.rs`, `tools\net.rs`): IcmpSendEcho2 (в том числе с TTL), GetBestRoute, GetIfEntry2, DnsQuery TXT к Team Cymru, Steam Web API `GetSDRConfig`, внешний IP у 1.1.1.1. Узел виноват, только если потери есть и дальше него: роутеры отвечают на пинг с низким приоритетом. Формат `netcheck.csv` и `netpath.json` — как в 2.x.
- **Запуск CS2** (`tools\play.rs`): сглаживание `cl_net_buffer_ticks` во всех профилях (запись `tool.play`), строка F9 в `autoexec.cfg`, игровой сеанс, «чёрный ящик». Сервер сообщества берётся из `logs\console_log.txt` Steam и опрашивается A2S_INFO раз в 3 секунды: обычные пинги хостинги ограничивают.
- **Удаление приложений** (`tools\apps.rs`): Appx по выбору человека, защищённые не показываются; Edge — штатным деинсталлятором (регион ЕЭЗ и копия cmd.exe как dllhost.exe на время удаления), OneDrive, удалённый доступ, службы Xbox.
- **Скачивание** (`tools\downloads.rs`): curl, большие файлы в 8 потоков, ссылки Guru3D и TechPowerUp — из форм на странице, файл проверяется по сигнатуре.
- **Диагностика** (`tools\diag.rs`): только чтение. Разбор текста (каналы памяти, netsh, формат звука, флаги совместимости) проверяется тестами.

### Игровой сеанс

Порядок важен: сначала всё, что будет изменено, записывается во флаг `GameSession`, а команда возврата — в `HKLM\...\RunOnce\KazumaGameSessionRestore`; только потом службы встают на паузу, Wi-Fi перестаёт искать сети, простой процессора выключается. Возврат: после выхода из игры, при следующем запуске программы (если cs2.exe не запущена) и через RunOnce при входе в Windows.

### Настройки CS2

- Игра хранит архивируемые переменные в `userdata\<SteamID>\730\local\cfg\cs2_machine_convars.vcfg` и перезаписывает файл при выходе: менять только при закрытой CS2, точечно, через `vdf.rs`. Не через `autoexec.cfg` — он затирал бы то, что человек поменял в меню.
- Новую переменную добавляй, только если у неё есть флаг `archive` и нет `cheat`, `developmentonly`, `defensive`, `replicated` и `per_user`. Флаги текущей версии: `DumpSource2/convars.txt` в SteamDatabase/GameTracking-CS2.
- К имени может быть дописана версия (`cl_teamid_overhead_mode$2`) — `Profile::actual_name`.
- Разрешение, графику, Reflex (кроме `game.cs2.video`), прицел, звук и клавиши не трогать.

### Скрипты автора LLC (assets\llc)

`Defender.ps1 DISABLE|ENABLE` (только в Безопасном режиме), `WindowsUpdate.ps1 -Action Enable`, `DriverUpdates.ps1 -Action Enable` — запускаются `run_script` в отдельном окне. Нужны для Защитника и чтобы снять блокировки, поставленные версией 2.x с правами TrustedInstaller (`unlock` у `sec.updates` и `sec.drivers`). Файлы — UTF-8 **с BOM** (Windows PowerShell 5.1 без BOM ломает кириллицу), байты хранятся как есть (`*.ps1 -text`). Не переписывай их целиком: это сторонний код.

Защитник: «В Безопасный режим» ставит флаг `ResumeScreen`, запись `RunOnce\*KazumaOptimizer` (со «*» выполняется и в Безопасном режиме) и `bcdedit /set {current} safeboot minimal`, затем перезагружает. В Безопасном режиме программа открывается на этом пункте; «Обычный режим» всё убирает и перезагружает.

## 6. Проверка изменений

```powershell
$env:PATH = "$env:LOCALAPPDATA\Programs\kazuma-binutils\ucrt64\bin;$env:PATH"   # as.exe, dlltool, windres
cargo test
cargo clippy --all-targets -- -D warnings
cargo test -- --ignored --nocapture        # чтение настоящей системы, проверка сети пингами
cargo run --example screenshots -- <папка> # снимки всех страниц в режиме «только чтение»
cargo build --release                      # target\release\KazumaOptimizer.exe
```

Сборка идёт без Visual Studio (цепочка GNU из `rust-toolchain.toml`), но `windows-sys` подключает DLL через raw-dylib, и rustc вызывает `dlltool`, а тот — `as.exe`. Без `windres` exe соберётся без значка и манифеста (с предупреждением).

Тесты проверяют:
- применение и откат каждого варианта каждого твика со сверкой всего реестра песочницы (сейчас 81 вариант, порог — 80) и откат без резервной копии;
- одно значение — один твик; целостность каталога и профилей;
- чтение state.json версии 2.x; запись/откат реестра, служб, задач, BCD, hosts, файлов; блокировку записи в ReadOnly;
- схему питания (батарея и кнопки не трогаются, объединение ввода-вывода выключено);
- игровой сеанс (запись до изменений и возврат), сглаживание, разбор журнала Steam и A2S_INFO, отчёт матча;
- выводы проверки сети, путь, точку потерь, историю 2.x и текст для провайдера;
- устройства (MSI и привязка с точным откатом), замер прерываний, разбор данных диагностики;
- путь «нажатие переключателя → рабочий поток → ядро» в песочнице.

## 7. Git

- Ветка `main` = то, что получают пользователи (через выпуск). Коммить по просьбе пользователя, пушить — по отдельной просьбе.
- Добавляй файлы поимённо, проверяй `git diff --cached --stat`. Сообщения коммитов — по-русски, по существу.
- Не коммить: `MyProgramsEXE/`, `target/`, личные файлы Steam.

## 8. Известные ограничения

- Полная блокировка обновлений в 3.0 обратима и проще, чем в 2.x: политики, службы с триггерами и задачи без захвата прав TrustedInstaller и без правки DACL. WaaSMedicSvc может со временем вернуть службы — тогда пункт покажет «частично», и его можно применить снова.
- Интервал прерываний USB и сети (IMOD) через RWEverything из Device Tweaker 2.x не перенесён: он пишет прямо в регистры устройств через сторонний драйвер.
- Обход драйвера UCPD через копию `reg.exe` не перенесён: кнопку виджетов `TaskbarDa` программа пишет обычным путём, при отказе — предупреждение в журнале.
- Изменения сетевой карты пишутся в класс устройства и действуют после перезагрузки или переподключения адаптера.
- Статус «Энергосбережение устройств» и «Профиль NVIDIA» берётся из записи о применении.
- Исключения Защитника без прав администратора не видны.

## 9. Отклонённые идеи (не добавлять без замеров)

Проверено и сознательно не сделано — чтобы не предлагать снова:
- `MouseDataQueueSize` / `KeyboardDataQueueSize` — буфер не добавляет задержку, а маленький теряет ввод на мышах 4–8 кГц.
- `bcdedit`: `disabledynamictick`, `useplatformtick`, `tscsyncpolicy`, `useplatformclock`, `x2apicpolicy`, `firstmegabytepolicy`, `avoidlowmemory`, `nolowmem`; отключение HPET в Диспетчере устройств — автор LLC против, диагностика предупреждает.
- `IRQ8Priority`, `SecondLevelDataCache`, `LargeSystemCache`, `IoPageLockLimit` — не работают в современных Windows.
- Очистка standby list (периодическая или разовая перед игрой): файлы игры потом заново читаются с диска.
- `TdrLevel=0`, `DisableWriteCombining`, `EnablePreemption=0` — вредно.
- Приоритет `csrss.exe` / `dwm.exe` через IFEO — поток сырого ввода и так в диапазоне реального времени.
- `GlobalTimerResolutionRequests=1` — CS2 сама запрашивает 1 мс; вернёт только системный шум 0,5 мс.
- TCP-твики — трафик CS2 по UDP.
- RSS сетевой карты отдельным пунктом — это делает страница «Прерывания и MSI» для NDIS-карт.
- Отключение программных перечислителей в Диспетчере устройств (Composite Bus, UMBus, NDIS Virtual) — прерываний у них нет, а ломается монтирование ISO и VPN.
- Auto HDR / VRR в `DirectXUserGlobalSettings` отдельным пунктом — эту строку уже меняет `game.fse`.
- Правка файлов CS2 (`gameinfo.gi`, DLL, VPK, карты) — они перечислены в `csgo.signatures` и `vpk.signatures`; с изменёнными файлами игра не пускает на серверы с VAC.
- Размытие, прозрачность и анимации меню CS2 (`panorama_disable_blur` и др.) — переменные с флагами `developmentonly hidden defensive`, движок их не меняет; стили лежат в подписанном `pak01`. Замер 13.12.2026 (Ryzen 5 4600H, RTX 2060, 1280×960, `timedemo`, по 3 прогона): обычный режим 151,2 FPS, без размытия 150,9, без интерфейса вовсе 151,0 — выигрыша нет, узкое место — процессор. Набор Valve «Reduced Settings» дал +3,6 %, но персонажи и оружие стали чёрными.
  - Методика: демка через `tv_record`, затем `+timedemoquit <демка>` — результат в `Source2BenchV2.csv`. Настройки изолировать переменной среды `USRLOCALCSGO`.
- Параметры запуска CS2: строк `-novid`, `-nojoy`, `-noreflex`, `-softparticlesdefaultoff`, `-limitvsconst` в файлах версии 1.42.0.1 нет, замеров пользы от `-high` и `-threads` тоже нет. `autoexec.cfg` игра исполняет сама.
- `engine_low_latency_sleep_after_client_tick`, `vprof_lite_auto`, `enable_boneflex` — публичных замеров нет. Замер 13.12.2026: `engine_low_latency_sleep_after_client_tick 1` и привязка к физическим ядрам (`0x555`) прироста не дали.
- `spec_replay_autostart` — не работает: `spec_replay_enable` в `gameinfo.gi` ограничена нулём. `violence_hblood` — кровь показывает попадания.
- Выбор релея Valve (`SDRClient_ForceRelayCluster`) — в публичной версии команда запрещена.
- CFG для cs2.exe через Exploit Protection — без проверки с VAC и Faceit не включать.
- `ApplicationPreLaunch` / `PageCombining` (MMAgent) — при отключённой SysMain эффекта нет.
- Экспериментальные ключи без публичных замеров: AFD `FastSendDatagramThreshold`, MMCSS-задача «Games», NVIDIA `RmGpsPsEnablePerCpuCoreDpc` и `RMLpwr*`, `NDIS TrackNblOwner`, `CoalescingTimerInterval`. Добавлять только с замером «до / после» (PresentMon, замер DPC).
