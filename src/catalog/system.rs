//! Раздел «Питание и устройства».

use super::*;
use crate::engine::RegData;
use crate::engine::power::{BALANCED, PowerValue};
use serde_json::{Value, json};

const MM: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const FS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem";
const POWER_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power";

// ----- Схема электропитания -----

const DISPLAY: &str = "7516b95f-f776-4464-8c53-06167f40cc99";
const SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
const BUTTONS: &str = "4f971e89-eebd-4455-a8de-9e59040e7347";

const fn v(sub: &'static str, setting: &'static str, ac: u32, dc: u32) -> PowerValue {
    PowerValue { sub, setting, ac, dc }
}

/// Отличия от «Сбалансированной» Windows: от сети и от батареи, время в секундах (0 — никогда).
/// Остальные параметры схемы остаются заводскими.
const PLAN: [PowerValue; 8] = [
    v(DISPLAY, "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e", 0, 60), // отключать экран
    // Windows притеняет экран за 15 секунд до отключения и гасит его на экране блокировки отдельным таймером
    v(DISPLAY, "17aaa29b-8b43-4b94-aafe-35f64daaf1ee", 0, 45), // уменьшать яркость
    v(DISPLAY, "8ec4b3a5-6868-48c2-be75-4f3044be88a7", 0, 60), // отключать экран блокировки
    v(SLEEP, "29f6c1db-86da-48c5-9fdb-f2b67b1f44da", 0, 0),    // сон
    v(SLEEP, "9d7815a6-7ee4-497e-8888-515a05f02364", 0, 0),    // гибернация
    v(SLEEP, "7bc4a2f9-d8fc-4469-b07b-33eb785aaca0", 0, 0),    // сон после пробуждения без участия человека
    v(BUTTONS, "7648efa3-dd9c-4e3e-b566-50f929386280", 0, 0),  // кнопка питания: действие не требуется
    v(BUTTONS, "5ca83367-6e45-459f-a27b-476b1d01c936", 0, 0),  // закрытие крышки: действие не требуется
];

fn power_plan(e: &mut Engine) -> Res {
    if let Some((id, _)) = e.active_scheme() {
        e.set_data("ActiveScheme", json!(id));
    }
    // Заводские значения возвращаются всем схемам Windows, чужие схемы при этом удаляются
    e.power_restore_defaults()?;
    e.power_set(BALANCED, &PLAN)?;
    e.power_activate(BALANCED)?;
    for other in e.power_schemes().into_iter().filter(|s| s != BALANCED) {
        e.power_delete(&other)?;
    }
    Ok(())
}

fn plan_status(e: &Engine, _: &Sys) -> Status {
    let Some((id, name)) = e.active_scheme() else { return Status::new(State::Default, "по умолчанию") };
    if id != BALANCED {
        return Status::new(State::Default, name);
    }
    // Параметров крышки и батареи на настольном компьютере может не быть
    let known: Vec<bool> = PLAN.iter().filter_map(|x| Some(e.power_value(BALANCED, x.sub, x.setting)? == (x.ac, x.dc))).collect();
    let ok = known.iter().filter(|x| **x).count();
    let others = e.power_schemes().iter().filter(|s| *s != BALANCED).count();
    match () {
        () if !known.is_empty() && ok == known.len() && others == 0 => Status::new(State::Applied, "без сна и отключения"),
        () if ok > 0 && e.record("power.plan").is_some() => Status::new(State::Partial, format!("частично ({ok} из {})", known.len())),
        () => Status::new(State::Default, "сбалансированная"),
    }
}

// ----- Энергосбережение устройств -----

const USB_VALUES: [&str; 4] = ["EnhancedPowerManagementEnabled", "SelectiveSuspendEnabled", "EnableSelectiveSuspend", "AllowIdleIrpInD3"];

fn devices_off(e: &mut Engine) -> Res {
    let out = e.powershell(
        "Энергосбережение устройств (MSPower_DeviceEnable)",
        "Get-CimInstance -Namespace root\\wmi -ClassName MSPower_DeviceEnable -ErrorAction SilentlyContinue | \
         Where-Object { $_.Enable } | ForEach-Object { try { $_.Enable = $false; Set-CimInstance -InputObject $_ -ErrorAction Stop; $_.InstanceName } catch { } }",
    )?;
    let names: Vec<Value> = out.text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| json!(l)).collect();
    e.set_data("Devices", Value::Array(names));
    for root in ["USB", "USBSTOR", "BTHUSB"] {
        let rp = format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{root}");
        for dev in e.subkeys(&rp) {
            for inst in e.subkeys(&format!(r"{rp}\{dev}")) {
                let dp = format!(r"{rp}\{dev}\{inst}\Device Parameters");
                if !e.key_exists(&dp) {
                    continue;
                }
                for name in USB_VALUES {
                    util::try_set(e, &dp, name, 0);
                }
            }
        }
    }
    Ok(())
}

fn devices_back(e: &mut Engine, rec: &Record) -> Res {
    let list: Vec<String> = rec.data.get("Devices").map(crate::engine::state::as_list).unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
    if list.is_empty() {
        return Ok(());
    }
    let script = format!(
        "$l = @({}); Get-CimInstance -Namespace root\\wmi -ClassName MSPower_DeviceEnable -ErrorAction SilentlyContinue | \
         Where-Object {{ $l -contains $_.InstanceName -and -not $_.Enable }} | ForEach-Object {{ try {{ $_.Enable = $true; Set-CimInstance -InputObject $_ -ErrorAction Stop }} catch {{ }} }}",
        util::ps_list(&list)
    );
    e.powershell("Возврат энергосбережения устройств", &script).map(drop)
}

// ----- Файл подкачки -----

fn pagefile(key: &'static str, label: &'static str, short: &'static str, value: Vec<String>) -> Choice {
    ch(key, label, short).with(vec![reg(MM, "PagingFiles", RegData::MultiSz(value))])
}

fn pagefile_status(e: &Engine, _: &Sys) -> Status {
    let items = match e.reg(MM, "PagingFiles") {
        Some(RegData::MultiSz(l)) => l,
        Some(RegData::Sz(s)) => vec![s],
        _ => vec![],
    };
    let Some(first) = items.iter().find(|s| !s.is_empty()) else { return Status::new(State::Applied, "выключен").with("none") };
    if first.starts_with("?:") {
        return Status::new(State::Default, "авто").with("auto");
    }
    let nums: Vec<u32> = first.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    match nums[..] {
        [a, b] if a == b && a > 0 => {
            let st = Status::new(State::Applied, format!("фикс. {} ГБ", (a as f32 / 1024.0 * 10.0).round() / 10.0));
            match a {
                8192 => st.with("f8"),
                16384 => st.with("f16"),
                _ => st,
            }
        }
        _ => Status::new(State::Default, "по выбору системы"),
    }
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::System, id, title);
    vec![
        Tweak {
            summary: "«Сбалансированная»: от сети без сна, крышка и кнопка не действуют",
            details: "Оставляет одну схему — «Сбалансированную» с заводскими значениями Windows, остальные схемы удаляет. \
                      Отличия от стандартной: при питании от сети экран не гаснет и компьютер не засыпает. От батареи экран \
                      гаснет через минуту, сон не наступает. Кнопка питания и закрытие крышки ничего не делают. Сон остаётся \
                      в меню «Пуск». Действует сразу.",
            impact: Impact::Medium,
            apply: Some(|e, _, _| power_plan(e)),
            revert: Some(|e, _, rec| {
                e.power_restore_defaults()?;
                let saved = rec.data.get("ActiveScheme").and_then(Value::as_str).map(String::from);
                let id = saved.filter(|g| e.power_schemes().contains(g)).unwrap_or_else(|| BALANCED.into());
                e.power_activate(&id)
            }),
            revert_default: Some(|e, _| {
                e.power_restore_defaults()?;
                e.power_activate(BALANCED)
            }),
            status: Some(plan_status),
            ..t("power.plan", "Схема электропитания")
        },
        Tweak {
            summary: "Мышь, клавиатура, звук и сеть не засыпают",
            details: "Снимает «Разрешить отключение этого устройства для экономии энергии» у всех устройств и \
                      отключает выборочную приостановку USB- и Bluetooth-устройств. Устройства не тратят время на \
                      пробуждение. Пробуждение ПК мышью и клавиатурой не меняется. На ноутбуке от батареи время работы \
                      немного сократится.",
            impact: Impact::Medium,
            reboot: true,
            apply: Some(|e, _, _| devices_off(e)),
            revert: Some(|e, _, rec| devices_back(e, rec)),
            status: Some(|e, _| Status::by_record(e, "power.devices", "применено")),
            ..t("power.devices", "Без энергосбережения устройств и USB")
        },
        Tweak {
            summary: "Discord, OBS и игра после Alt+Tab не уходят на слабые ядра",
            details: "Power Throttling (EcoQoS) переводит «фоновые» процессы на энергоэффективные ядра и низкие частоты. \
                      Под это попадают Discord, OBS, браузер с трансляцией и сама игра на секунды после Alt+Tab. Твик \
                      выключает его и постоянную оценку энергопотребления процессов. Сильнее всего заметно на Intel с \
                      E-ядрами и на ноутбуках.",
            reboot: true,
            entries: vec![
                reg(format!(r"{POWER_KEY}\PowerThrottling"), "PowerThrottlingOff", 1),
                reg(POWER_KEY, "EnergyEstimationEnabled", 0).or(1),
            ],
            ..t("power.throttling", "Без Power Throttling (EcoQoS)")
        },
        Tweak {
            summary: "Полная загрузка Windows при каждом включении",
            details: "Отключает гибернацию и быстрый запуск. Windows заново загружает ядро и драйверы. Файл hiberfil.sys \
                      удаляется, спящий режим сохраняется.",
            reboot: true,
            entries: vec![reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 0).or(1)],
            apply: Some(|e, _, _| {
                e.set_data("Hibernate", json!(e.reg_u32(POWER_KEY, "HibernateEnabled").unwrap_or(1)));
                e.exec("powercfg", &["/hibernate", "off"]).map(drop)
            }),
            revert: Some(|e, _, rec| match rec.data.get("Hibernate").and_then(Value::as_u64) {
                Some(1) | None => e.exec("powercfg", &["/hibernate", "on"]).map(drop),
                _ => Ok(()),
            }),
            revert_default: Some(|e, _| e.exec("powercfg", &["/hibernate", "on"]).map(drop)),
            ..t("power.hibernate", "Без быстрого запуска и гибернации")
        },
        Tweak {
            kind: Kind::Page(Tool::Devices),
            impact: Impact::High,
            reboot: true,
            summary: "Привязка прерываний USB, видеокарты, сети и звука к ядрам",
            details: "Распределяет прерывания по ядрам вручную или автоматически. Для каждого устройства доступен выбор \
                      режима MSI. Сравнить нагрузку по ядрам можно на странице «Замер DPC и ISR».",
            ..t("tool.devicetweaker", "Прерывания устройств и MSI")
        },
        Tweak {
            kind: Kind::Page(Tool::Interrupts),
            summary: "Сколько времени каждое ядро и каждый драйвер тратят на прерывания",
            details: "Показывает долю времени ISR и DPC на каждом ядре, самые долгие вызовы каждого драйвера и текущее \
                      разрешение системного таймера. Замер длится 10 секунд в простое или 20 секунд в игре.",
            ..t("tool.interrupts", "Замер прерываний и DPC")
        },
        Tweak {
            kind: Kind::Page(Tool::Frames),
            summary: "Средний FPS, 1 % и 0,1 % медленных кадров до и после настройки",
            details: "Записывает время каждого кадра CS2 в течение минуты и сравнивает замеры между собой. Данные о \
                      кадрах даёт сама Windows, к процессу игры программа не обращается.",
            ..t("tool.frames", "Замер FPS в CS2")
        },
        Tweak {
            summary: "Ядро в памяти, без отметок доступа и коротких имён 8.3",
            details: "Ядро и драйверы не выгружаются в файл подкачки; NTFS не обновляет время последнего доступа при \
                      каждом чтении файла и не создаёт короткие имена 8.3. Эффект небольшой — меньше лишних записей \
                      на диск.",
            reboot: true,
            entries: vec![
                reg(MM, "DisablePagingExecutive", 1).or(0),
                reg(FS, "NtfsDisableLastAccessUpdate", 0x8000_0001).or(0x8000_0002),
                reg(FS, "NtfsDisable8dot3NameCreation", 1).or(2),
            ],
            ..t("sys.ntfs", "Память и NTFS без лишних записей")
        },
        Tweak {
            summary: "Автоматический размер, фиксированные 8 или 16 ГБ, отключение",
            details: "Фиксированный размер сохраняется во время игры. Без файла подкачки уменьшается доступный объём \
                      выделяемой памяти и меняются условия записи дампов сбоев.",
            reboot: true,
            choices: {
                let drive = system_drive();
                vec![
                    pagefile("auto", "Автоматически, как в Windows", "авто", vec![r"?:\pagefile.sys".into()]),
                    pagefile("f8", "Фиксированный 8 ГБ на системном диске", "фикс. 8 ГБ", vec![format!(r"{drive}\pagefile.sys 8192 8192")]).rec(),
                    pagefile("f16", "Фиксированный 16 ГБ на системном диске", "фикс. 16 ГБ", vec![format!(r"{drive}\pagefile.sys 16384 16384")]),
                    pagefile("none", "Отключить", "выключен", vec![]),
                ]
            },
            default_choice: Some("auto"),
            status: Some(pagefile_status),
            ..t("sys.pagefile", "Файл подкачки")
        },
        Tweak {
            summary: "Первые матчи после чистки диска без статтеров",
            details: "Очистка диска и «Контроль памяти» периодически удаляют кэш шейдеров DirectX. После этого CS2 \
                      заново компилирует шейдеры, и первые матчи идут со статтерами. Твик запрещает только \
                      автоматическую очистку этого кэша: вручную его по-прежнему можно удалить.",
            entries: vec![reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\VolumeCaches\D3D Shader Cache", "Autorun", 0).or(1)],
            ..t("sys.shadercache", "Не удалять кэш шейдеров")
        },
        Tweak {
            kind: Kind::Action,
            summary: "Компиляция сборок .NET, задачи простоя и оптимизация дисков",
            details: "Запускает отложенную компиляцию .NET, задачи простоя Windows и оптимизацию накопителей. Выполнение \
                      может занять от минуты до получаса.",
            choices: vec![ch("run", "Выполнить сейчас", "выполнить").rec()],
            apply: Some(|e, _, _| {
                let net = crate::engine::system_root().join("Microsoft.NET");
                for fw in ["Framework64", "Framework"] {
                    let ngen = net.join(fw).join(r"v4.0.30319\ngen.exe");
                    if ngen.is_file() {
                        e.log(Level::Info, format!(".NET ({fw}): компиляция отложенных сборок"));
                        e.run_program(&ngen, &["executeQueuedItems"])?;
                    }
                }
                e.log(Level::Info, "Задачи простоя Windows (выполняются в фоне ещё несколько минут)");
                e.exec("rundll32", &["advapi32.dll,ProcessIdleTasks"])?;
                e.log(Level::Info, "Оптимизация дисков: TRIM для SSD, дефрагментация HDD");
                e.exec("defrag", &["/C", "/O", "/H"]).map(drop)
            }),
            ..t("sys.idletasks", "Выполнить отложенные задачи сейчас")
        },
        Tweak {
            kind: Kind::Action,
            summary: "Выбор аудиоустройств и настройка монопольного режима",
            details: "Открывает окно «Звук» со вкладками «Воспроизведение» и «Запись». Настройки монопольного режима \
                      находятся в свойствах устройства на вкладке «Дополнительно».",
            choices: vec![ch("open", "Открыть окно «Звук»", "открыть").rec()],
            apply: Some(|e, _, _| e.open_item("control.exe", Some("mmsys.cpl,,0"))),
            ..t("tool.sound", "Звук: лишние устройства")
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::power::{self, HIGH_PERFORMANCE, POWER_SAVER};
    use crate::engine::tests::Sandbox;

    /// Меняются только экран, сон, кнопка питания и крышка.
    #[test]
    fn plan_changes_only_the_display_sleep_button_and_lid() {
        assert!(PLAN.iter().all(|x| power::guid(x.sub).is_some() && power::guid(x.setting).is_some()));
        let get = |id: &str| PLAN.iter().find(|x| x.setting == id).map(|x| (x.ac, x.dc));
        assert_eq!(get("3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e"), Some((0, 60)), "экран: от сети никогда, от батареи минута");
        assert_eq!(get("29f6c1db-86da-48c5-9fdb-f2b67b1f44da"), Some((0, 0)), "сон: никогда");
        assert_eq!(get("7648efa3-dd9c-4e3e-b566-50f929386280"), Some((0, 0)), "кнопка питания");
        assert_eq!(get("5ca83367-6e45-459f-a27b-476b1d01c936"), Some((0, 0)), "крышка");
        // Кнопка сна и действие при разряде батареи остаются заводскими
        assert!(PLAN.iter().all(|x| x.sub != "e73a048d-bf27-4f12-9731-8b2076e8891f" && x.setting != "96996bc0-ad50-47ec-923b-6f41874dd9eb"));
    }

    #[test]
    fn only_the_balanced_scheme_remains_and_the_previous_one_returns() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let t = tweaks().into_iter().find(|t| t.id == "power.plan").unwrap();
        let custom = "11111111-2222-3333-4444-555555555555";
        e.fakes.insert("power:schemes".into(), format!("{BALANCED},{HIGH_PERFORMANCE},{POWER_SAVER},{custom}"));
        e.fakes.insert("power:active".into(), HIGH_PERFORMANCE.into());
        assert_eq!(status(&t, e, &s).text, "Высокая производительность");
        apply(&t, None, e, &s).unwrap();
        assert_eq!((e.power_schemes(), e.active_scheme().unwrap().0), (vec![BALANCED.to_string()], BALANCED.to_string()));
        assert_eq!(status(&t, e, &s).state, State::Applied);
        // Параметр изменили в «Параметрах» Windows
        e.fakes.insert(format!("power:{BALANCED}:29f6c1db-86da-48c5-9fdb-f2b67b1f44da"), "0,600".into());
        assert_eq!(status(&t, e, &s).state, State::Partial);
        revert(&t, e, &s).unwrap();
        assert_eq!(e.active_scheme().unwrap().0, HIGH_PERFORMANCE);
        assert_eq!(e.power_schemes().len(), 3);
    }

    /// В записи вариант, которого в каталоге нет: пункт применяется, исходная схема сохраняется.
    #[test]
    fn record_with_a_removed_variant_is_still_usable() {
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let t = tweaks().into_iter().find(|t| t.id == "power.plan").unwrap();
        e.begin("power.plan", "Схема электропитания");
        e.set_data("ActiveScheme", json!(HIGH_PERFORMANCE));
        e.finish(Some("balanced"), true, true).unwrap();
        e.fakes.insert("power:active".into(), BALANCED.into());
        assert_eq!(status(&t, e, &s).state, State::Default);
        apply(&t, None, e, &s).unwrap();
        assert_eq!(e.record("power.plan").unwrap().data["ActiveScheme"], HIGH_PERFORMANCE);
        revert(&t, e, &s).unwrap();
        assert_eq!(e.active_scheme().unwrap().0, HIGH_PERFORMANCE);
    }
}
