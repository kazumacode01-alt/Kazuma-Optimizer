//! Настройки самой CS2 в профилях Steam.
//!
//! Игра перезаписывает эти файлы при выходе, поэтому менять их можно, только когда она закрыта.
//! Правятся архивируемые переменные, которые Valve разрешает менять игроку.

use super::*;
use crate::engine::Mode;
use crate::vdf::Vdf;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const ABSENT: &str = "<absent>";
const VIDEO: &str = r"730\local\cfg\cs2_video.txt";
const CONVARS: &str = r"730\local\cfg\cs2_machine_convars.vcfg";

/// Режим экрана задаёт пара fullscreen + coop_fullscreen. r_low_latency — NVIDIA Reflex или AMD Anti-Lag 2.
const VIDEO_VALUES: [(&str, &str); 4] =
    [("setting.fullscreen", "1"), ("setting.coop_fullscreen", "0"), ("setting.mat_vsync", "0"), ("setting.r_low_latency", "1")];

struct Convar {
    name: &'static str,
    value: &'static str,
    /// Значение самой игры.
    default: &'static str,
    /// Входит и в «Чистый», и в «Максимум»; иначе только в «Максимум».
    clean: bool,
}

const fn cv(name: &'static str, value: &'static str, default: &'static str, clean: bool) -> Convar {
    Convar { name, value, default, clean }
}

const HUD: [Convar; 15] = [
    cv("cl_hud_radar_blur_background", "false", "true", true),
    cv("cl_allow_animated_avatars", "false", "true", true),
    cv("r_drawtracers_firstperson", "false", "true", true),
    cv("cl_show_clan_in_death_notice", "false", "true", true),
    cv("r_show_build_info", "false", "true", true),
    cv("cl_teamcounter_playercount_instead_of_avatars", "true", "false", false),
    cv("cl_hide_avatar_images", "1", "0", false),
    cv("cl_disable_round_end_report", "true", "false", false),
    cv("cl_itemimages_dynamically_generated", "0", "2", false),
    cv("cl_ragdoll_limit", "4", "20", false),
    cv("cl_hud_radar_background_alpha", "1", "0.627", false),
    cv("cl_hud_radar_map_additive", "false", "true", false),
    cv("cl_obs_interp_enable", "false", "true", false),
    cv("cl_deathcampanel_position_dynamic", "0", "1", false),
    cv("eom_local_player_defeat_anim_enabled", "false", "true", false),
];

fn hud_set(choice: Option<&str>) -> impl Iterator<Item = &'static Convar> {
    let (max, any) = (choice == Some("max"), choice.is_some());
    HUD.iter().filter(move |c| any && (max || c.clean))
}

struct Profile {
    path: PathBuf,
    doc: Vdf,
    /// Раздел, где лежат значения.
    section: Vec<String>,
}

impl Profile {
    fn key<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        self.section.iter().map(String::as_str).chain([name]).collect()
    }

    /// Игра дописывает к имени версию настройки («cl_x$2»), если Valve её сбрасывала.
    fn actual_name(&self, name: &str) -> String {
        let section: Vec<&str> = self.section.iter().map(String::as_str).collect();
        let versioned = |k: &String| {
            k.split_once('$').is_some_and(|(n, v)| n.eq_ignore_ascii_case(name) && !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        };
        let keys = self.doc.keys(&section).unwrap_or_default();
        keys.into_iter().find(|k| k.eq_ignore_ascii_case(name) || versioned(k)).unwrap_or_else(|| name.into())
    }

    fn get(&self, name: &str) -> Option<String> {
        self.doc.get(&self.key(&self.actual_name(name)))
    }

    fn set(&mut self, name: &str, value: &str) -> bool {
        let name = self.actual_name(name);
        let section = self.section.clone();
        let path: Vec<&str> = section.iter().map(String::as_str).chain([name.as_str()]).collect();
        if value == ABSENT { self.doc.remove(&path) } else { self.doc.set(&path, value) }
    }
}

fn video_profiles(s: &Sys) -> Vec<Profile> {
    let load = |u: PathBuf| {
        let path = u.join(VIDEO);
        let doc = Vdf::read(&path)?;
        let root = doc.keys(&[])?.into_iter().find(|k| doc.keys(&[k]).is_some())?;
        Some(Profile { path, doc, section: vec![root] })
    };
    s.steam_users().into_iter().filter_map(load).collect()
}

fn convar_profiles(s: &Sys) -> Vec<Profile> {
    let load = |u: PathBuf| {
        let path = u.join(CONVARS);
        let doc = Vdf::read(&path)?;
        doc.keys(&["config", "convars"])?;
        Some(Profile { path, doc, section: vec!["config".into(), "convars".into()] })
    };
    s.steam_users().into_iter().filter_map(load).collect()
}

/// Логические переменные игра пишет как true/false, но принимает и 1/0.
fn same(a: &str, b: &str) -> bool {
    let norm = |x: &str| match x {
        "true" => "1".to_string(),
        "false" => "0".to_string(),
        _ => x.to_string(),
    };
    norm(a) == norm(b)
}

fn assert_closed(e: &Engine) -> Res {
    if e.mode() != Mode::Test && crate::process_running("cs2.exe") {
        return Err("CS2 запущена. Закройте игру: при выходе она перезапишет файлы настроек.".into());
    }
    Ok(())
}

/// Приводит профили к нужным значениям. Исходные хранятся в `Old`: путь файла → имя → значение.
/// Значения, которых в новом варианте нет, возвращаются к исходным.
fn apply_values(e: &mut Engine, profiles: Vec<Profile>, names: &[&str], want: &dyn Fn(&str) -> Option<&'static str>) -> Res {
    assert_closed(e)?;
    if profiles.is_empty() {
        return Err("Файлы настроек CS2 не найдены. Запустите игру хотя бы один раз.".into());
    }
    for mut p in profiles {
        let file = p.path.display().to_string();
        let saved = e.record_data("Old", &file);
        let mut old = saved.clone();
        let mut changed = false;
        for name in names {
            let current = p.get(name);
            match want(name) {
                Some(v) => {
                    old.entry(*name).or_insert_with(|| json!(current.as_deref().unwrap_or(ABSENT)));
                    if !current.is_some_and(|c| same(&c, v)) {
                        changed |= p.set(name, v);
                    }
                }
                None => {
                    if let Some(Value::String(v)) = old.remove(*name) {
                        changed |= p.set(name, &v);
                    }
                }
            }
        }
        // Сначала запоминаем, потом пишем: если запись сорвётся, откат всё равно знает исходное
        if let Some(d) = e.data_mut("Old") {
            if !d.is_object() {
                *d = json!({});
            }
            d[&file] = Value::Object(old);
        }
        if changed {
            e.write_file(&p.path, p.doc.text())?;
        }
    }
    Ok(())
}

fn restore_values(e: &mut Engine, profiles: Vec<Profile>, old: impl Fn(&str) -> Map<String, Value>) -> Res {
    assert_closed(e)?;
    for mut p in profiles {
        let mut changed = false;
        for (name, v) in old(&p.path.display().to_string()) {
            changed |= v.as_str().is_some_and(|v| p.set(&name, v));
        }
        if changed {
            e.write_file(&p.path, p.doc.text())?;
        }
    }
    Ok(())
}

fn saved_in(rec: &Record) -> impl Fn(&str) -> Map<String, Value> {
    move |file| rec.data.get("Old").and_then(|o| o.get(file)).and_then(Value::as_object).cloned().unwrap_or_default()
}

fn matches(profiles: &[Profile], values: &[(&str, &str)]) -> (usize, usize) {
    let ok = |p: &Profile| values.iter().filter(|(n, v)| p.get(n).is_some_and(|c| same(&c, v))).count();
    (profiles.iter().map(ok).sum(), profiles.len() * values.len())
}

fn profile_count(n: usize) -> Option<String> {
    Some(match n {
        0 => "Файлы настроек CS2 не найдены: запустите игру хотя бы один раз.".into(),
        n => format!("Найдено профилей Steam с настройками CS2: {n}."),
    })
}

fn hud_values(choice: &str) -> Vec<(&'static str, &'static str)> {
    hud_set(Some(choice)).map(|c| (c.name, c.value)).collect()
}

fn hud_status(_: &Engine, s: &Sys) -> Status {
    let profiles = convar_profiles(s);
    let (max, max_total) = matches(&profiles, &hud_values("max"));
    let (clean, clean_total) = matches(&profiles, &hud_values("clean"));
    match () {
        () if max_total == 0 => Status::new(State::Unavailable, "нет файлов настроек CS2"),
        () if max == max_total => Status::new(State::Applied, "максимум").with("max"),
        () if clean == clean_total => Status::new(State::Applied, "чистый").with("clean"),
        () => Status::ratio(clean, clean_total),
    }
}

fn video_status(_: &Engine, s: &Sys) -> Status {
    let profiles = video_profiles(s);
    let (ok, total) = matches(&profiles, &VIDEO_VALUES);
    match () {
        () if total == 0 => Status::new(State::Unavailable, "нет файлов настроек CS2"),
        () if ok == total => Status::new(State::Applied, "полный экран"),
        () if profiles[0].get("setting.fullscreen").as_deref() != Some("1") => Status::new(State::Default, "не полный экран"),
        () => Status::ratio(ok, total),
    }
}

pub fn tweaks() -> Vec<Tweak> {
    vec![
        Tweak {
            summary: "Полный экран, Reflex включён, V-Sync выключен",
            details: "Настоящий полный экран работает, только если сама CS2 стоит в режиме «Полный экран», а у многих \
                      включён «Полноэкранный в окне». Меняются четыре настройки во всех профилях Steam. Разрешение, \
                      качество графики и остальное не трогаются. Игра должна быть закрыта.",
            impact: Impact::Medium,
            needs: &[Need::Cs2],
            apply: Some(|e, s, _| {
                let names = VIDEO_VALUES.map(|(n, _)| n);
                apply_values(e, video_profiles(s), &names, &|n| VIDEO_VALUES.iter().find(|(x, _)| *x == n).map(|(_, v)| *v))
            }),
            revert: Some(|e, s, rec| restore_values(e, video_profiles(s), saved_in(rec))),
            status: Some(video_status),
            note: Some(|_, s| profile_count(video_profiles(s).len())),
            ..Tweak::new(Section::Game, "game.cs2.video", "CS2: полный экран и Reflex")
        },
        Tweak {
            summary: "Без размытия под радаром, лишних надписей и анимаций",
            details: "Обычные настройки игрока, поэтому для VAC и Faceit это безопасно. «Чистый»: радар без размытия, \
                      статичные аватары, без трасс своих пуль, тегов команд и строки с версией. «Максимум» убирает \
                      ещё аватары, отчёт раунда и плавные переходы камеры, делает фон радара непрозрачным и оставляет \
                      не больше 4 тел. Это про чистый экран, а не про FPS: в замерах кадров не прибавилось. Прицел, \
                      звук и клавиши не трогаются. Игра должна быть закрыта.",
            needs: &[Need::Cs2],
            choices: vec![
                Choice { key: "clean", label: "Чистый — без размытия и лишних надписей", short: "чистый", recommended: true, entries: vec![] },
                Choice { key: "max", label: "Максимум — ещё без аватаров, отчёта раунда и переходов", short: "максимум", recommended: false, entries: vec![] },
            ],
            apply: Some(|e, s, c| {
                let names = HUD.map(|v| v.name);
                let choice = c.map(String::from);
                apply_values(e, convar_profiles(s), &names, &|n| hud_set(choice.as_deref()).find(|v| v.name == n).map(|v| v.value))
            }),
            revert: Some(|e, s, rec| restore_values(e, convar_profiles(s), saved_in(rec))),
            revert_default: Some(|e, s| {
                restore_values(e, convar_profiles(s), |_| HUD.iter().map(|v| (v.name.into(), json!(v.default))).collect())
            }),
            status: Some(hud_status),
            note: Some(|_, s| profile_count(convar_profiles(s).len())),
            ..Tweak::new(Section::Game, "game.cs2.hud", "CS2: чистый интерфейс")
        },
    ]
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    const VIDEO_SAMPLE: &str = "\"video.cfg\"\n{\n\t\"Version\"\t\t\"16\"\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.fullscreen\"\t\t\"0\"\n\t\"setting.coop_fullscreen\"\t\t\"1\"\n\t\"setting.mat_vsync\"\t\t\"1\"\n}\n";
    const CONVAR_SAMPLE: &str = "\"config\"\n{\n\t\"convars\"\n\t{\n\t\t\"cl_hud_radar_blur_background$2\"\t\t\"true\"\n\t\t\"cl_ragdoll_limit\"\t\t\"12\"\n\t\t\"sensitivity\"\t\t\"1.1\"\n\t}\n}\n";

    /// Компьютер с двумя профилями Steam во временной папке.
    pub fn with_steam(sandbox: &Sandbox) -> Sys {
        let steam = sandbox.dir.join("Steam");
        for user in ["111", "222", "0", "anonymous"] {
            for (file, text) in [(VIDEO, VIDEO_SAMPLE), (CONVARS, CONVAR_SAMPLE)] {
                let path = steam.join("userdata").join(user).join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
        }
        Sys { cs2: Some(steam.join("cs2.exe")), steam: Some(steam), ..Sys::sample() }
    }

    fn read(s: &Sys, user: &str, file: &str) -> String {
        std::fs::read_to_string(s.steam.as_ref().unwrap().join("userdata").join(user).join(file)).unwrap()
    }

    #[test]
    fn switching_hud_variants_returns_every_byte() {
        let mut sb = Sandbox::new();
        let s = with_steam(&sb);
        let t = tweaks().into_iter().find(|t| t.id == "game.cs2.hud").unwrap();
        for c in ["clean", "max", "clean", "max"] {
            apply(&t, Some(c), &mut sb.e, &s).unwrap();
            assert_eq!(status(&t, &sb.e, &s).choice, Some(c));
        }
        let text = read(&s, "111", CONVARS);
        assert!(text.contains("\"cl_hud_radar_blur_background$2\"\t\t\"false\"") && text.contains("\"sensitivity\"\t\t\"1.1\""));
        assert_eq!(read(&s, "0", CONVARS), CONVAR_SAMPLE, "служебный профиль не трогается");

        // Вернулись на «Чистый»: лишние переменные «Максимума» — к исходным
        apply(&t, Some("clean"), &mut sb.e, &s).unwrap();
        assert!(read(&s, "222", CONVARS).contains("\"cl_ragdoll_limit\"\t\t\"12\""));
        revert(&t, &mut sb.e, &s).unwrap();
        for u in ["111", "222"] {
            assert_eq!(read(&s, u, CONVARS), CONVAR_SAMPLE);
        }
    }

    #[test]
    fn video_returns_every_byte() {
        let mut sb = Sandbox::new();
        let s = with_steam(&sb);
        let t = tweaks().into_iter().find(|t| t.id == "game.cs2.video").unwrap();
        assert_eq!(status(&t, &sb.e, &s).text, "не полный экран");
        apply(&t, None, &mut sb.e, &s).unwrap();
        assert_eq!(status(&t, &sb.e, &s).state, State::Applied);
        assert!(read(&s, "111", VIDEO).contains("\"setting.defaultres\"\t\t\"1280\""));
        revert(&t, &mut sb.e, &s).unwrap();
        assert_eq!(read(&s, "111", VIDEO), VIDEO_SAMPLE);
    }
}
