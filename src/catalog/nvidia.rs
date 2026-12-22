//! Профиль драйвера NVIDIA: сохранённые глобальные параметры панели управления и настройки профиля CS2.
//!
//! Снимок сделан 20.12.2026 с настроенного драйвера 621.14: сюда входят все параметры, которые были заданы
//! вручную, в том числе скрытые в панели NVIDIA. Параметры пишет сама программа через NvAPI.

use super::*;
use crate::engine::nvidia::{BASE_PROFILE, DrsData, DrsValue};
use serde_json::Value;

const ID: &str = "game.nvidia";
const CS2_PROFILE: &str = "Counter-strike 2";
const STEAM_PROFILE: &str = "Valve Steam WebHelper";
const PROFILES: [&str; 3] = [BASE_PROFILE, CS2_PROFILE, STEAM_PROFILE];

/// Глобальные параметры (базовый профиль): номер и значение.
const GLOBAL: [(u32, u32); 41] = [
    (0x0005_F543, 0),           // режим низкой задержки: состояние в панели — без «Ультра»
    (0x000F_00BA, 1),           // Resizable BAR: включён
    (0x000F_00BB, 1),           // Resizable BAR: параметры
    (0x0019_BB68, 0),           // фильтрация текстур: отрицательное отклонение УД — разрешить
    (0x002E_CAF2, 1),           // фильтрация текстур: трилинейная оптимизация
    (0x005A_375C, 0x9686_1077), // вертикальный синхроимпульс: разрывы кадра
    (0x0064_B541, 1),           // частота обновления: наивысшая доступная
    (0x007B_A09E, 1),           // заранее подготовленные кадры: 1
    (0x0084_CD70, 1),           // фильтрация текстур: оптимизация анизотропного фильтра
    (0x0098_7251, 0),           // плавность SILK
    (0x00A8_79CF, 0x0841_6747), // вертикальный синхроимпульс: выключен
    (0x00AC_8497, 0xFFFF_FFFF), // кэш шейдеров: без ограничения
    (0x00CE_2691, 20),          // фильтрация текстур: высокая производительность
    (0x00D5_E9C6, 0),
    (0x00E7_3211, 1), // фильтрация текстур: анизотропная оптимизация по образцу
    (0x101A_E763, 0), // чередование кадров на нескольких видеокартах
    (0x101E_61A9, 1), // анизотропная фильтрация: степень
    (0x1034_CB89, 0), // FXAA в профилях драйвера
    (0x1035_DB89, 0), // Ansel в профилях драйвера
    (0x103B_CCB5, 1), // анизотропная фильтрация: без принудительной замены
    (0x1057_EB71, 0), // управление электропитанием: адаптивное
    (0x1075_D972, 0), // Ansel: выключен
    (0x107D_639D, 0), // сглаживание: гамма-коррекция
    (0x107E_FC5B, 1), // сглаживание: режим
    (0x1083_5000, 0), // режим низкой задержки «Ультра»: выключен
    (0x1094_F157, 0), // G-SYNC: глобальный переключатель
    (0x1094_F1F7, 0), // G-SYNC: запрошенное состояние
    (0x10A8_79AC, 1),
    (0x10A8_79CE, 0), // переменная частота обновления
    (0x10A8_79CF, 1),
    (0x10D2_BB16, 0), // анизотропная фильтрация: управляет приложение
    (0x10D7_73D2, 0), // сглаживание: параметр
    (0x10E3_0043, 0),
    (0x10EC_ECC9, 2), // CUDA: без выделения системной памяти
    (0x1194_F158, 0), // G-SYNC: выключен для всех игр
    (0x2072_C5A3, 2), // OpenGL: совместимость с GDI — автоматически
    (0x208F_3F2E, 1),
    (0x2099_2431, 3),
    (0x20C1_221E, 1), // потоковая оптимизация: включена
    (0x20D6_90F8, 0), // способ вывода Vulkan и OpenGL
    (0x5016_6C5E, 1),
];

/// Resizable BAR: предел размера, 64-битное число.
const REBAR_LIMIT: (u32, [u8; 8]) = (0x000F_00FF, [0, 0, 0, 0x40, 0, 0, 0, 0]);

const CS2: [(u32, u32); 4] = [
    (0x007B_A09E, 0), // заранее подготовленные кадры: по выбору игры
    (0x00AB_AB21, 0), // резкость масштабирования
    (0x1035_DB89, 0), // Ansel
    (0x1083_5000, 0), // режим низкой задержки «Ультра»: выключен
];

const STEAM: [(u32, u32); 1] = [(0x1074_C972, 0)]; // FXAA в окнах Steam

fn values() -> Vec<DrsValue> {
    let numbers = |profile: &'static str, list: &'static [(u32, u32)]| list.iter().map(move |(id, v)| DrsValue::new(profile, *id, Some(DrsData::Dword(*v))));
    numbers(BASE_PROFILE, &GLOBAL)
        .chain(numbers(CS2_PROFILE, &CS2))
        .chain(numbers(STEAM_PROFILE, &STEAM))
        .chain([DrsValue::new(BASE_PROFILE, REBAR_LIMIT.0, Some(DrsData::Binary(REBAR_LIMIT.1.to_vec())))])
        .collect()
}

/// Совпавшие параметры и всего параметров. `None` — драйвер не отвечает.
fn compare(e: &Engine) -> Option<(usize, usize)> {
    let now = e.nvidia_profiles(&PROFILES)?;
    let list: Vec<DrsValue> = values().into_iter().filter(|v| now.present.contains(&v.profile)).collect();
    let ok = list.iter().filter(|v| now.values.get(&v.key()) == v.value.as_ref()).count();
    Some((ok, list.len()))
}

fn status(e: &Engine, _: &Sys) -> Status {
    match compare(e) {
        None => Status::new(State::Unavailable, "драйвер не отвечает"),
        Some((ok, total)) => Status::ratio(ok, total),
    }
}

fn note(e: &Engine, _: &Sys) -> Option<String> {
    let (ok, total) = compare(e)?;
    Some(format!("Сейчас в драйвере совпадает {ok} из {total} сохранённых параметров."))
}

fn apply(e: &mut Engine) -> Res {
    let now = e.nvidia_profiles(&PROFILES).ok_or("Драйвер NVIDIA не отвечает")?;
    let list = values();
    if let Some(saved) = e.data_mut("Drs") {
        // Копия параметра делается один раз: повторное применение исходное значение не заменяет
        let mut kept: Vec<DrsValue> = saved.as_array().into_iter().flatten().filter_map(DrsValue::from_json).collect();
        for v in list.iter().filter(|v| now.present.contains(&v.profile)) {
            if kept.iter().all(|k| k.key() != v.key()) {
                kept.push(DrsValue::new(&v.profile, v.id, now.values.get(&v.key()).cloned()));
            }
        }
        *saved = Value::Array(kept.iter().map(DrsValue::to_json).collect());
    }
    e.set_nvidia(&list)
}

fn revert(e: &mut Engine, rec: &Record) -> Res {
    let saved: Vec<DrsValue> = rec.data.get("Drs").and_then(Value::as_array).into_iter().flatten().filter_map(DrsValue::from_json).collect();
    if saved.is_empty() {
        return Err("Исходные параметры драйвера не сохранены.".into());
    }
    e.set_nvidia(&saved)
}

/// Без резервной копии: сохранённые параметры возвращаются к значениям драйвера.
fn reset(e: &mut Engine, _: &Sys) -> Res {
    let list: Vec<DrsValue> = values().into_iter().map(|v| DrsValue { value: None, ..v }).collect();
    e.set_nvidia(&list)
}

pub fn tweak() -> Tweak {
    Tweak {
        summary: "Ваши глобальные параметры панели NVIDIA и профиля CS2",
        details: "Возвращает сохранённые настройки драйвера: вертикальная синхронизация и G-SYNC выключены, в очереди \
                  один кадр, фильтрация текстур — «Высокая производительность», управление электропитанием адаптивное, \
                  потоковая оптимизация и Resizable BAR включены, кэш шейдеров без ограничения. В профиле CS2 очередью \
                  кадров управляет игра. Остальные параметры драйвера не меняются. Действует при следующем запуске игры.",
        impact: Impact::High,
        needs: &[Need::Nvidia],
        apply: Some(|e, _, _| apply(e)),
        revert: Some(|e, _, rec| revert(e, rec)),
        revert_default: Some(reset),
        status: Some(status),
        note: Some(note),
        ..Tweak::new(Section::Game, ID, "Профиль драйвера NVIDIA")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Mode;
    use crate::engine::tests::Sandbox;
    use serde_json::json;

    fn state(e: &Engine) -> std::collections::BTreeMap<(String, u32), DrsData> {
        e.nvidia_profiles(&PROFILES).unwrap().values
    }

    /// Драйвер до применения: одно значение совпадает, другие отличаются, есть посторонний параметр.
    fn seed(e: &mut Engine) {
        for (p, id, v) in [
            (BASE_PROFILE, 0x1057_EB71u32, "dword:00000001"),
            (BASE_PROFILE, 0x20C1_221E, "dword:00000001"),
            (BASE_PROFILE, 0x1234_5678, "dword:00000007"),
            (CS2_PROFILE, 0x007B_A09E, "dword:00000002"),
        ] {
            e.fakes.insert(format!("drs:{p}|{id:08X}"), v.into());
        }
    }

    #[test]
    fn saved_settings_are_applied_and_the_driver_returns_exactly() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak());
        seed(e);
        let before = state(e);
        assert_eq!(super::super::status(&t, e, &s).state, State::Partial);

        // Повторное применение исходные значения не подменяет
        for _ in 0..2 {
            super::super::apply(&t, None, e, &s).unwrap();
            assert_eq!(super::super::status(&t, e, &s).state, State::Applied);
        }
        let now = state(e);
        let get = |p: &str, id: u32| now.get(&(p.to_string(), id)).cloned();
        assert_eq!(get(BASE_PROFILE, 0x1057_EB71), Some(DrsData::Dword(0)), "адаптивное электропитание");
        assert_eq!(get(BASE_PROFILE, 0x00A8_79CF), Some(DrsData::Dword(0x0841_6747)), "синхронизация выключена");
        assert_eq!(get(CS2_PROFILE, 0x007B_A09E), Some(DrsData::Dword(0)));
        assert_eq!(get(BASE_PROFILE, 0x1234_5678), Some(DrsData::Dword(7)), "посторонний параметр не тронут");

        super::super::revert(&t, e, &s).unwrap();
        assert_eq!(state(e), before);
        assert!(e.record(ID).is_none());
    }

    /// Драйвера нет — пункт недоступен, а не «по умолчанию».
    #[test]
    fn a_missing_driver_makes_the_item_unavailable() {
        let mut sb = Sandbox::new();
        let (e, s, t) = (&mut sb.e, Sys::sample(), tweak());
        e.set_nvidia(&values()).unwrap();
        assert_eq!(super::super::status(&t, e, &s).state, State::Applied);
        e.fakes.insert("drs:absent".into(), String::new());
        assert_eq!(super::super::status(&t, e, &s).state, State::Unavailable);
    }

    #[test]
    fn snapshot_is_complete_and_unique() {
        let list = values();
        assert_eq!(list.iter().filter(|v| v.profile == BASE_PROFILE).count(), 42);
        let mut keys: Vec<_> = list.iter().map(DrsValue::key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), list.len(), "параметр указан дважды");
        assert_eq!(list[0].to_json(), json!({ "Profile": BASE_PROFILE, "Id": 0x0005_F543, "Value": "dword:00000000" }));
    }

    /// Только чтение: насколько драйвер этого компьютера совпадает со снимком.
    #[test]
    #[ignore = "читает настоящую систему"]
    fn driver_of_this_computer() {
        let e = Engine::new(Mode::ReadOnly, Engine::default_data_dir()).unwrap();
        let Some(now) = e.nvidia_profiles(&PROFILES) else { return println!("драйвера NVIDIA нет") };
        println!("профили: {:?}; задано параметров: {}", now.present, now.values.len());
        for v in values() {
            let cur = now.values.get(&v.key());
            if cur != v.value.as_ref() {
                println!("{} 0x{:08X}: в драйвере {cur:?}, в снимке {:?}", v.profile, v.id, v.value);
            }
        }
        println!("{:?}", compare(&e));
    }
}
