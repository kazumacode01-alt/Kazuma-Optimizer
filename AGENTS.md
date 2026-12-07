# AGENTS.md — Kazuma Optimizer 2

Инструкции для AI-агентов и разработчиков. Пользовательская документация — в README.md. Меняешь архитектуру, поля каталога или правила — обнови этот файл в том же коммите.

## 1. Безопасность (CRITICAL)

- **Не запускай оптимизатор в рабочем режиме на машине разработчика.** Запрещено: `Start.bat`, `Core\Main.ps1` без `-Preview`, а также скрипты из `Scripts\` (Defender, WindowsUpdate, DriverUpdates, device_tweaker, RemoveApps, PowerPlan и т. д.). Они меняют живую систему: реестр, службы, BCD, DACL, удаляют Appx. Шелл агента может уже иметь права администратора, и тогда UAC не спросит.
- **Безопасно запускать:**
  - `Tests\Run-Tests.ps1` — режим Test, реестр перенаправлен в песочницу `HKCU\Software\KazumaOptimizer.Test`, которая удаляется в конце;
  - `Core\Main.ps1 -Preview` — режим ReadOnly: любые записи бросают исключение, разрешены только команды чтения из `$script:KzReadOnlyAllow`;
  - `Tools\Fix-Encoding.ps1` — меняет только файлы проекта.
- Приоритет проекта — минимальные задержки и максимум FPS в CS2. Твики, снижающие защиту, допустимы, но обязаны иметь тег `'Защита'` и честное описание цены. Необратимые действия — тег `'Необратимо'` и `NoRevert`.
- Не добавляй загрузку или выполнение удалённого кода (`irm … | iex`) и не отключай проверку TLS (`curl -k`, `ServerCertificateValidationCallback`).
- В репозиторий не должны попадать личные данные: логины и SteamID, файлы Steam `config.vdf` / `localconfig.vdf`, логи `device_tweaker` с ID оборудования, резервные копии.
- `bootstrap.ps1` раздаёт пользователям ветку `main` как есть. Коммить и пушь только по просьбе пользователя.

## 2. Архитектура

```
Start.bat               Проверка прав (fsutil) и самоповышение → powershell -File Core\Main.ps1
bootstrap.ps1           Установщик: скачивает main.zip, папка Kazuma_Optimizer(N) на Рабочем столе. UTF-8 БЕЗ BOM
Core\Main.ps1           Точка входа: загрузка ядра, сведений о системе, каталога; -Preview для предпросмотра
Core\Engine.ps1         Ядро: режимы Live/ReadOnly/Test, журнал, ВСЕ примитивы изменения системы, резервные копии, применение/откат/статус
Core\System.ps1         Сведения о системе (только чтение): ОС, железо, GPU, NIC (NDIS/NetAdapterCx), Steam/CS2, защита, перезагрузка
Core\Vdf.ps1            Чтение/запись Steam KeyValues без потерь (неизменённый файл записывается байт в байт)
Core\UI.ps1             Отрисовка: цвета ANSI (256), кадры, список с прокруткой и панелью описания, диалоги, консольные задачи
Core\Screens.ps1        Экраны: главное меню, раздел, карточка твика, профили, откат, журнал, скачивание программ
Core\Diagnostics.ps1    Диагностика (только чтение) и её экран
Tweaks\Catalog.ps1      Разделы меню и общие помощники твиков
Tweaks\*.ps1            Каталог твиков по разделам (порядок в файле = порядок в меню); Profiles.ps1 — профили
Scripts\                Самостоятельные скрипты: Defender, WindowsUpdate, DriverUpdates, Services(+ServiceLists),
                        RemoveApps, InstallApps, device_tweaker (+pci.ids, RWEVERYTHING), PowerPlan, nvidia_profile
Tests\Run-Tests.ps1     Тесты
Tools\Fix-Encoding.ps1  Нормализация кодировок
```

Данные пользователя лежат в `%ProgramData%\KazumaOptimizer`:
- `state.json` — резервные копии исходных значений и флаги;
- `Logs\` — журнал;
- `Backup\` — копии файлов.

Хранятся вне папки проекта, потому что `bootstrap.ps1` при каждой установке создаёт новую папку.

## 3. Ядро (Core\Engine.ps1)

**Главное правило:** система меняется только функциями ядра:
- реестр: `Set-KzReg`, `Remove-KzReg`, `Remove-KzRegKey`, `Set-KzRegViaCopiedRegExe` (обход UCPD для `TaskbarDa`);
- службы, загрузчик, задачи: `Set-KzServiceStart`, `Set-KzBcd`, `Remove-KzBcd`, `Set-KzTaskEnabled`;
- hosts и файлы: `Set-KzHostsBlock`, `Remove-KzHostsBlock`, `Backup-KzFile`;
- запуск и действия: `Invoke-KzExternal` (внешние exe), `Invoke-KzScript` (скрипт из `Scripts\` в той же консоли), `Invoke-KzAction 'Описание' { ... }` (всё остальное — Appx, CIM, Set-NetOffloadGlobalSetting, файлы).

`Tests\Run-Tests.ps1` проверяет это по AST: опасные команды и методы в `Core\` (кроме Engine.ps1) и `Tweaks\` допустимы только внутри scriptblock'а `Invoke-KzAction`.

**Режимы:**
- `Live` — обычная работа.
- `ReadOnly` — предпросмотр: записи бросают исключение, внешние команды только из `$script:KzReadOnlyAllow`.
- `Test` — реестр перенаправлен в песочницу; `Invoke-KzExternal`, `Invoke-KzAction` и `Invoke-KzScript` только пишут вызов в `$script:KzTestCalls`; hosts — во временный файл.

**Резервные копии.** `Invoke-KzApply` создаёт или берёт запись твика (`$script:KzContext`), и каждый примитив сохраняет исходное состояние при первом касании: значение и тип, созданные разделы, удалённые разделы целиком, тип запуска служб, значения BCD, состояние задач. Повторное применение (в том числе другого варианта) первую копию не перезаписывает.

**Откат** (`Invoke-KzRevert`):
- если копия есть — восстанавливает всё в обратном порядке, затем вызывает `Revert` твика;
- если копии нет — ставит значения Windows по умолчанию: `DefaultChoice`, поля `Default` у записей `KReg`, `RevertDefault`.

**Статус** (`Get-KzStatus`, с кешем):
- пользовательский `Status`;
- иначе вариант, чьи записи совпадают с реестром;
- иначе доля совпавших записей (без записей, где целевое значение равно значению по умолчанию).

Ту же долю для своего набора записей считает `Get-KzEntriesStatus`. Пример — `priv.telemetry`: разделы автологгеров есть не во всех версиях Windows, поэтому записи для них собираются при выполнении и пишутся только в существующие разделы.

## 4. Каталог (Tweaks\*.ps1)

```powershell
Add-KzTweak @{
    Id = 'game.timer'; Section = 'game'; Impact = 'Низкое'; Reboot = $true
    Title = 'Прерывания системного таймера на ядре 0 (SerializeTimerExpiration)'
    Description = 'Что делает, зачем, чем платим.'
    Registry = @(KReg 'HKLM:\SYSTEM\...\kernel' 'SerializeTimerExpiration' 1)   # -Default 1 / '<delete>' (по умолчанию — удалить)
}
```

**Поля:**
- `Kind`: `Tweak`, `Action` (без отката), `Tool` (запуск инструмента, выполняется в обычном экране консоли).
- `Impact`: `Высокое`, `Среднее`, `Низкое`.
- `Tags`: `Защита`, `Необратимо`.
- `Requires`: `Win11`, `NVIDIA`, `Steam`, `CS2`, `SafeMode`, `NotSafeMode`, `Ram16`. Допустимы и у отдельных вариантов.
- `Choices`: `@{ Key; Label; Short; Recommended; Requires; Registry; Apply }`.
- `DefaultChoice` — вариант, совпадающий с Windows по умолчанию.
- Скриптблоки `Apply`/`Revert`/`RevertDefault`/`Status`/`Note`. `Note` — динамическая строка для карточки, например определённый тип драйвера.
- Флаги `Reboot`, `RestartExplorer`, `NoRevert`; `Screen` — имя функции своего экрана.
- Записи `KReg` со значением `'<delete>'` означают «удалить значение».

**Правила:**
- Переменные, к которым скриптблоки обращаются при выполнении, называй `$script:KzИмя`. Обычные переменные уровня файла используются только при загрузке, их могут переопределить другие файлы.
- Функции, возвращающие коллекции, возвращают их без унарной запятой (`return $list`), а потребители оборачивают результат в `@()`. Запятая (`return , $x`) нужна там, где массив присваивается и не должен развернуться: `ConvertTo/From-KzRawValue`, `Split-KzWrap`, VDF. Такие результаты не передавай в конвейер — используй `foreach`.
- Новый твик обязан проходить цикл «применение → статус → откат → реестр как до применения» в `Run-Tests.ps1`. Для этого допиши начальное состояние в `Initialize-Seed`, если твику нужны существующие разделы.
- Профили (`Tweaks\Profiles.ps1`): `Items = @(@{ Id; Choice; Off; When })`, `Manual` — ручные шаги. Применяются в порядке разделов меню.

## 5. Связанные скрипты (Scripts\)

Перенесены из версии 1.x и вызываются через `Invoke-KzScript`. Это большие файлы: Defender ≈5,8 тыс. строк, WindowsUpdate ≈3,9 тыс., device_tweaker ≈21,7 тыс. Целиком их не читай: ищи `^function` и читай нужные диапазоны, не переписывай целиком.

- `Defender.ps1 DISABLE|ENABLE` — только в Безопасном режиме. Пункт `sec.defender` сам ставит `safeboot minimal` и запись `HKLM\...\RunOnce\*KazumaOptimizer`, поэтому после загрузки оптимизатор открывается на этом экране (флаг `ResumeScreen`).
- `WindowsUpdate.ps1 -Action Disable|Enable|ManualMode|AutoMode|Status` и `DriverUpdates.ps1 -Action Disable|Enable|Status` используют общее состояние `HKLM\SOFTWARE\WUBlocker` (`ManualUpdateMode`, `DriverUpdatesLocked`, копии SDDL и триггеров). Не переименовывай эти ключи в одном скрипте без другого.
- `device_tweaker.ps1` — WinForms GUI; `-AutoOptimize -Backup yes -NicMsi yes` — без окна. Пишет `Scripts\logs\` и `device_settings_backup.json` — не коммитить.
- `PowerPlan.ps1 -Mode Performance|Balanced|RestoreDefaults` — схема CS2_Optimized на GUID «Высокой производительности». Если схемы нет (Modern Standby), она создаётся копией.
- `RemoveApps.ps1 [-KeepBasics]`.
- `InstallApps.ps1 <N|all>` — список приложений `$apps` разбирается экраном `Show-KzInstallApps` регулярным выражением: формат записи `"N" = @("Имя", "URL", "файл", "")` не меняй. `curl` работает с `--ssl-no-revoke`, без `-k`.
- `nvidia_profile.ps1 -NpiPath` — профиль LLC. Перед импортом ядро копирует `nvdrsdb*.bin` для отката.
- `Services.ps1` (+ `ServiceLists.ps1`) — TUI служб. Использует ANSI: Main.ps1 включает VT и `HKCU\Console\VirtualTerminalLevel`.

## 6. Кодировки (CRITICAL)

- `*.ps1` — UTF-8 **с BOM**: Windows PowerShell 5.1 без BOM читает файл в cp1251 и ломает кириллицу и `—`. Исключение: `bootstrap.ps1` — **без BOM** (запускается через `irm | iex`).
- `Start.bat` — UTF-8 без BOM, CRLF, кириллица только после `chcp 65001`. Других `.bat` в проекте нет: вся логика в PowerShell.
- Только синтаксис PowerShell 5.1: никаких `??`, `?.`, тернарного оператора, `` `u{} ``, `&&`.
- После правок: `powershell -NoProfile -File Tools\Fix-Encoding.ps1`, затем тесты. В `.gitattributes` для `*.ps1` стоит `-text`: байты (BOM и CRLF) хранятся как есть.

## 7. Проверка изменений

```powershell
powershell -NoProfile -File Tools\Fix-Encoding.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File Tests\Run-Tests.ps1        # должно быть «ошибок 0»
powershell -NoProfile -ExecutionPolicy Bypass -File Core\Main.ps1 -Preview -NoColor -Width 110 -Height 34
```

`-Preview` без прав администратора показывает неверные статусы части пунктов: разделы вроде `WMI\Autologger` недоступны для чтения и выглядят отсутствующими. Проверяй статусы в шелле администратора.

Тесты проверяют:
- кодировки и синтаксис PowerShell 5.1;
- AST-правило из раздела 3;
- валидность каталога и профилей;
- применение и откат каждого варианта каждого твика с перечитыванием `state.json`;
- откат без резервной копии;
- блокировку записи в режимах ReadOnly и Test;
- hosts и VDF;
- отрисовку всех экранов и ширину строк.

## 8. Git

- Ветка `main` = то, что получают пользователи. Коммить по просьбе пользователя, пушить — по отдельной просьбе.
- Добавляй файлы поимённо, проверяй `git diff --cached --stat`. Сообщения коммитов — по-русски, по существу.
- Не коммить: `MyProgramsEXE/`, `Scripts/logs/`, `Scripts/device_settings_backup.json`, личные файлы Steam (см. `.gitignore`).

## 9. Известные ограничения

Перенесено из версии 1.x, не исправлено:
- Полная блокировка обновлений (`WindowsUpdate.ps1`) при снятии ставит фиксированный защищённый DACL вместо исходного дескриптора, правит XML задач в `System32\Tasks` напрямую и удаляет раздел `AU` целиком.
- `DriverUpdates.ps1` открывает разделы, запертые полной блокировкой, и не запирает их обратно.

Прочее:
- Изменения NIC пишутся в класс устройства и применяются после перезагрузки или переподключения адаптера.
- Статус «Энергосбережение устройств» и «Профиль NVIDIA» берётся из записи о применении: фактическое состояние без медленных запросов не читается.
