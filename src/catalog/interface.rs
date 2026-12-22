//! Раздел «Интерфейс Windows».

use super::*;
use crate::engine::RegData;
use crate::engine::system::StartType;

const DESK: &str = r"HKCU\Control Panel\Desktop";
const ADV: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const ACC: &str = r"HKCU\Control Panel\Accessibility";
const CLSID: &str = r"HKCU\Software\Classes\CLSID";
const CONTEXT_MENU: &str = r"HKCU\Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const W32TIME: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\W32Time";

/// Политики виджетов и ленты новостей. С декабря 2026 их охраняет драйвер Windows UCPD: запись может не пройти.
const WIDGETS: [(&str, &str); 2] = [
    (r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests"),
    (r"HKLM\SOFTWARE\Policies\Microsoft\Windows\Windows Feeds", "EnableFeeds"),
];

/// Виджеты остались включены: политику не дал записать драйвер UCPD.
fn widgets_note(e: &Engine, _: &Sys) -> Option<String> {
    let off = e.reg(WIDGETS[0].0, WIDGETS[0].1) == Some(RegData::Dword(0));
    (e.record("ui.taskbar").is_some() && !off).then(|| {
        "Виджеты не выключены: их политику охраняет драйвер Windows UCPD. Виджеты убирает удаление приложения «Виджеты» \
         на странице «Удаление приложений»."
            .into()
    })
}

fn bin(hex: &str) -> RegData {
    RegData::Binary(crate::engine::value::unhex(hex).unwrap_or_default())
}

fn sync_time(e: &mut Engine) -> Res {
    if !e.exec("tzutil", &["/s", "Qyzylorda Standard Time"])?.ok() {
        e.exec("tzutil", &["/s", "West Asia Standard Time"])?;
    }
    e.set_reg(&format!(r"{W32TIME}\Parameters"), "Type", "NTP")?;
    e.set_reg(&format!(r"{W32TIME}\TimeProviders\NtpClient"), "Enabled", 1)?;
    e.set_reg(&format!(r"{W32TIME}\Config"), "MaxPosPhaseCorrection", 0xFFFF_FFFFu32)?;
    e.set_reg(&format!(r"{W32TIME}\Config"), "MaxNegPhaseCorrection", 0xFFFF_FFFFu32)?;
    e.set_service_start("w32time", StartType::Automatic)?;
    e.exec("sc", &["triggerinfo", "w32time", "start/networkon", "stop/networkoff"])?;
    e.start_service("w32time")?;
    e.exec("w32tm", &["/config", "/manualpeerlist:time.windows.com,0x9 pool.ntp.org,0x9", "/syncfromflags:manual", "/update"])?;
    if e.exec("w32tm", &["/resync", "/force"])?.ok() {
        return Ok(());
    }
    std::thread::sleep(std::time::Duration::from_secs(2));
    if e.exec("w32tm", &["/resync", "/rediscover"])?.ok() {
        Ok(())
    } else {
        Err("Часовой пояс установлен, но синхронизировать время не удалось — проверьте интернет.".into())
    }
}

/// Раскладки через командлеты Windows: русская, казахская или казахская внутри русского языка.
fn languages(e: &mut Engine, mode: &str) -> Res {
    let script = format!(
        r#"
$Mode = '{mode}'
$list = Get-WinUserLanguageList
$ru = '0419:00000419'; $kzOnRu = '0419:0000043F'
$new = New-WinUserLanguageList 'en-US'; $new.Clear()
$addedRu = $false
foreach ($item in $list) {{
    if ($item.LanguageTag -match '^kk' -and $Mode -eq 'combo') {{ continue }}
    if ($item.LanguageTag -match '^ru') {{
        if (-not $addedRu) {{
            $r = (New-WinUserLanguageList 'ru-RU')[0]
            $r.InputMethodTips.Clear(); $r.InputMethodTips.Add($ru)
            if ($Mode -eq 'combo') {{ $r.InputMethodTips.Add($kzOnRu) }}
            $new.Add($r); $addedRu = $true
        }}
        continue
    }}
    $new.Add($item)
}}
if (-not $addedRu -and $Mode -in @('ru', 'combo')) {{
    $r = (New-WinUserLanguageList 'ru-RU')[0]
    if ($Mode -eq 'combo') {{ $r.InputMethodTips.Clear(); $r.InputMethodTips.Add($ru); $r.InputMethodTips.Add($kzOnRu) }}
    $new.Add($r)
}}
if ($Mode -eq 'kk' -and -not ($list | Where-Object {{ $_.LanguageTag -match '^kk' }})) {{ $new.Add((New-WinUserLanguageList 'kk-KZ')[0]) }}
Set-WinUserLanguageList $new -Force -WarningAction SilentlyContinue
"#
    );
    e.powershell(&format!("Раскладки: {mode}"), &script)?;
    if mode == "combo" {
        // Смена языка — Alt+Shift, смена раскладки РУС/КАЗ — Ctrl+Shift
        let toggle = r"HKCU\Keyboard Layout\Toggle";
        e.set_reg(toggle, "Hotkey", "1")?;
        e.set_reg(toggle, "Language Hotkey", "1")?;
        e.set_reg(toggle, "Layout Hotkey", "2")?;
    }
    Ok(())
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Interface, id, title);
    vec![
        Tweak {
            restart_explorer: true,
            summary: "Без анимаций, теней и прозрачности, шрифты остаются чёткими",
            details: "Пресет «Обеспечить наилучшее быстродействие»: без анимаций окон, меню и панели задач, теней, \
                      Aero Peek и прозрачности. Сглаживание шрифтов ClearType остаётся. Меньше работы для композитора \
                      DWM, особенно на слабых видеокартах и при игре в окне. Полностью применится после повторного \
                      входа в систему.",
            entries: vec![
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects", "VisualFXSetting", 2),
                reg(DESK, "UserPreferencesMask", bin("9012038010000000")).or(bin("9E1E078012000000")),
                text(format!(r"{DESK}\WindowMetrics"), "MinAnimate", "0").or("1"),
                text(DESK, "DragFullWindows", "0").or("1"),
                text(DESK, "FontSmoothing", "2").or("2"),
                reg(DESK, "FontSmoothingType", 2).or(2),
                reg(ADV, "ListviewAlphaSelect", 0).or(1),
                reg(ADV, "ListviewShadow", 0).or(1),
                reg(ADV, "TaskbarAnimations", 0).or(1),
                reg(r"HKCU\Software\Microsoft\Windows\DWM", "EnableAeroPeek", 0).or(1),
                reg(r"HKCU\Software\Microsoft\Windows\DWM", "AlwaysHibernateThumbnails", 0).or(0),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency", 0).or(1),
            ],
            ..t("ui.visual", "Визуальные эффекты на быстродействие")
        },
        Tweak {
            summary: "Меню открываются сразу, клавиши повторяются быстрее",
            details: "Меню и подсказки открываются без задержки (MenuShowDelay 0, наведение 10 мс), минимальная пауза \
                      перед автоповтором клавиши и максимальная скорость повтора. Применится после повторного входа.",
            entries: vec![
                text(DESK, "MenuShowDelay", "0").or("400"),
                text(r"HKCU\Control Panel\Mouse", "MouseHoverTime", "10").or("400"),
                text(r"HKCU\Control Panel\Keyboard", "KeyboardDelay", "0").or("1"),
                text(r"HKCU\Control Panel\Keyboard", "KeyboardSpeed", "31").or("31"),
            ],
            ..t("ui.response", "Мгновенные меню и быстрый повтор клавиш")
        },
        Tweak {
            summary: "Пять Shift подряд не выкинут из игры на рабочий стол",
            details: "Пять нажатий Shift или долгое удержание правого Shift и Num Lock открывают окна специальных \
                      возможностей и сворачивают игру посреди раунда. Твик отключает только эти сочетания, сами \
                      функции остаются в Параметрах. Заодно Windows перестаёт приглушать звук игры на 80 %, когда в \
                      Discord начинается звонок. Применится после повторного входа.",
            entries: vec![
                text(format!(r"{ACC}\StickyKeys"), "Flags", "506").or("510"),
                text(format!(r"{ACC}\Keyboard Response"), "Flags", "122").or("126"),
                text(format!(r"{ACC}\ToggleKeys"), "Flags", "58").or("62"),
                reg(r"HKCU\Software\Microsoft\Multimedia\Audio", "UserDuckingPreference", 3),
            ],
            ..t("ui.hotkeys", "Без залипания клавиш и приглушения звука")
        },
        Tweak {
            restart_explorer: true,
            summary: "Без виджетов, поля поиска и кнопки «Представление задач»",
            details: "Убирает поле поиска и кнопку «Представление задач», политикой выключает виджеты вместе с их \
                      кнопкой и ленту новостей (процесс Widgets больше не работает в фоне), показывает все значки в \
                      трее и убирает секунды из часов. Если политику виджетов не даёт записать драйвер Windows UCPD, \
                      виджеты убирает удаление приложения «Виджеты».",
            entries: vec![
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search", "SearchboxTaskbarMode", 0).or(1),
                reg(ADV, "ShowTaskViewButton", 0).or(1),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer", "EnableAutoTray", 0).or(1),
                reg(ADV, "ShowSecondsInSystemClock", 0).or(0),
            ],
            // Значение TaskbarDa охраняет драйвер UCPD, кнопку виджетов убирает политика Dsh. Её драйвер тоже может
            // охранять: тогда пункт применяется без неё, а карточка называет пропуск.
            apply: Some(|e, _, _| {
                for icon in e.subkeys(r"HKCU\Control Panel\NotifyIconSettings") {
                    e.set_reg(&format!(r"HKCU\Control Panel\NotifyIconSettings\{icon}"), "IsPromoted", 1)?;
                }
                for (path, name) in WIDGETS {
                    if let Err(why) = e.set_reg(path, name, 0) {
                        e.log(Level::Warn, format!("Виджеты не выключены: {why}"));
                    }
                }
                Ok(())
            }),
            revert_default: Some(|e, _| {
                for (path, name) in WIDGETS {
                    if e.value_exists(path, name)
                        && let Err(why) = e.delete_reg(path, name)
                    {
                        e.log(Level::Warn, format!("Не возвращено: {why}"));
                    }
                }
                Ok(())
            }),
            note: Some(widgets_note),
            ..t("ui.taskbar", "Чистая панель задач")
        },
        Tweak {
            restart_explorer: true,
            summary: "Проводник сразу открывает «Этот компьютер»",
            details: "Проводник открывается на «Этот компьютер», из панели навигации убираются «Главная», «Галерея» и \
                      «Сеть».",
            entries: vec![
                reg(ADV, "LaunchTo", 1),
                reg(format!(r"{CLSID}\{{f874310e-b6b7-47dc-bc84-b9e6b38f5903}}"), "System.IsPinnedToNameSpaceTree", 0),
                reg(format!(r"{CLSID}\{{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}}"), "System.IsPinnedToNameSpaceTree", 0),
                reg(format!(r"{CLSID}\{{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}}"), "System.IsPinnedToNameSpaceTree", 0),
            ],
            ..t("ui.explorer", "Проводник без «Главной» и «Галереи»")
        },
        Tweak {
            restart_explorer: true,
            summary: "В быстром доступе только папки, закреплённые вами",
            details: "Windows сама добавляет к закреплённым папкам те, что вы часто открываете, и они идут вперемешку. \
                      Твик снимает галочку «Показывать часто используемые папки». Журнал не удаляется — после отката \
                      папки вернутся.",
            entries: vec![reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer", "ShowFrequent", 0)],
            ..t("ui.frequent", "Только закреплённые папки")
        },
        Tweak {
            restart_explorer: true,
            needs: &[Need::Win11],
            summary: "Полное меню правой кнопки без «Показать дополнительные»",
            details: "Возвращает полное контекстное меню Windows 10 без промежуточного пункта «Показать дополнительные \
                      параметры».",
            entries: vec![text(format!(r"{CONTEXT_MENU}\InprocServer32"), "(Default)", "")],
            revert_default: Some(|e, _| e.delete_key(CONTEXT_MENU)),
            ..t("ui.contextmenu", "Классическое контекстное меню")
        },
        Tweak {
            restart_explorer: true,
            summary: "Видны скрытые файлы и расширения имён",
            details: "Проводник показывает скрытые файлы и расширения имён. Защищённые системные файлы остаются \
                      скрытыми.",
            entries: vec![reg(ADV, "Hidden", 1).or(2), reg(ADV, "HideFileExt", 0).or(1), reg(ADV, "ShowSuperHidden", 0).or(0)],
            ..t("ui.hiddenfiles", "Скрытые файлы и расширения")
        },
        Tweak {
            restart_explorer: true,
            summary: "Тёмный режим системы, приложений и Office",
            details: "Тёмная тема для Windows, приложений и Microsoft Office.",
            entries: vec![
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme", 0).or(1),
                reg(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "SystemUsesLightTheme", 0).or(1),
                reg(r"HKCU\Software\Microsoft\Office\16.0\Common", "UI Theme", 4),
            ],
            ..t("ui.darktheme", "Тёмная тема Windows и Office")
        },
        Tweak {
            summary: "История скопированного по Win+V",
            details: "Включает журнал буфера обмена и службы, которые ему нужны (cbdhsvc и WpnUserService), и снимает \
                      политику, запрещающую push-уведомления, — без неё журнал не работает.",
            entries: vec![
                reg(r"HKCU\Software\Microsoft\Clipboard", "EnableClipboardHistory", 1),
                reg(r"HKLM\SYSTEM\CurrentControlSet\Services\cbdhsvc", "Start", 2).or(2),
                reg(r"HKLM\SYSTEM\CurrentControlSet\Services\WpnUserService", "Start", 2).or(2),
                unset(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\CurrentVersion\PushNotifications", "NoToastApplicationNotification"),
                unset(r"HKCU\Software\Policies\Microsoft\Windows\CurrentVersion\PushNotifications", "NoToastApplicationNotification"),
            ],
            ..t("ui.clipboard", "Журнал буфера обмена (Win+V)")
        },
        Tweak {
            reboot: true,
            summary: "Отключение аппаратного наложения плоскостей в Windows",
            details: "Multiplane Overlay (MPO) участвует в выводе окон. Отключение меняет способ их отрисовки и может \
                      устранить мерцание при работе с несколькими мониторами. Время кадра в CS2 до и после сравнивает \
                      страница «Замер FPS».",
            entries: vec![reg(r"HKLM\SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode", 5), reg(r"HKLM\SOFTWARE\Microsoft\Windows\Dwm", "OverlayMinFPS", 0)],
            ..t("ui.mpo", "Отключить MPO (при мерцании)")
        },
        Tweak {
            kind: Kind::Action,
            summary: "Часовой пояс UTC+05:00 и точное время из интернета",
            details: "Ставит часовой пояс UTC+05:00 (Кызылорда / Астана), включает синхронизацию с time.windows.com и \
                      pool.ntp.org без ограничения на величину коррекции, запускает службу времени и сразу \
                      синхронизирует часы.",
            choices: vec![ch("sync", "Поставить пояс и синхронизировать", "выполнить").rec()],
            apply: Some(|e, _, _| sync_time(e)),
            ..t("ui.time", "Время: UTC+05:00 и синхронизация")
        },
        Tweak {
            kind: Kind::Action,
            summary: "Русская и казахская раскладки",
            details: "Добавляет русский язык, казахский язык или русскую и казахскую раскладки внутри русского языка \
                      (раскладки — Ctrl+Shift, языки — Alt+Shift). Остальные языки в списке сохраняются.",
            choices: vec![
                ch("combo", "Русская + казахская раскладка (Ctrl+Shift)", "рус + каз").rec(),
                ch("ru", "Добавить русскую раскладку", "русская"),
                ch("kk", "Добавить казахский язык", "казахский"),
            ],
            apply: Some(|e, _, c| languages(e, c.unwrap_or("combo"))),
            ..t("ui.language", "Языки и раскладки")
        },
    ]
}
