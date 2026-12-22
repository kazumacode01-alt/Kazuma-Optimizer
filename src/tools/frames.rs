//! Замер кадров CS2 через PresentMon: средний FPS, редкие медленные кадры и сравнение «до и после».
//! PresentMon читает события Windows о выводе кадров и не обращается к процессу игры.

use super::downloads;
use crate::engine::signature::Trust;
use crate::engine::system::local_time;
use crate::engine::{Engine, Mode, Res};
use serde::{Deserialize, Serialize};

pub const GAME: &str = "cs2.exe";
/// Длительность замера и пауза перед ним, секунд.
pub const SECONDS: u64 = 60;
pub const DELAY: u64 = 10;
const FILE: &str = "frames.json";
/// Сколько замеров хранится.
const KEEP: usize = 30;

/// Итог замера.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frames {
    /// Когда закончен («2026-12-22T18:05:00»).
    pub at: String,
    pub seconds: f64,
    pub frames: usize,
    pub fps: f64,
    /// Средний FPS худшего 1 % и 0,1 % кадров.
    pub low1: f64,
    pub low01: f64,
    /// Время кадра, быстрее которого 99 % кадров, мс.
    pub p99: f64,
    /// Сколько миллисекунд кадра занимали процессор и видеокарта.
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    /// Способ вывода кадра: «Hardware: Independent Flip».
    pub mode: String,
    /// Настройки программы, применённые в момент замера: «game.hags=on».
    pub applied: Vec<String>,
}

/// Разбор CSV PresentMon. Считается цепочка вывода с наибольшим числом кадров: у игры может быть и вторая.
pub fn parse(csv: &str) -> Option<Frames> {
    let mut lines = csv.lines().skip_while(|l| !l.starts_with("Application,"));
    let head: Vec<&str> = lines.next()?.split(',').collect();
    let column = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let time = column(&["MsBetweenPresents", "FrameTime", "msBetweenPresents"])?;
    let (chain, mode) = (column(&["SwapChainAddress"])?, column(&["PresentMode"]));
    let (cpu, gpu) = (column(&["MsCPUBusy", "CPUBusy"]), column(&["MsGPUBusy", "GPUBusy"]));
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect::<Vec<_>>()).filter(|r| r.len() == head.len()).collect();
    let main = most_common(rows.iter().map(|r| r[chain]))?;
    let rows: Vec<&Vec<&str>> = rows.iter().filter(|r| r[chain] == main).collect();
    let numbers = |at: usize| rows.iter().filter_map(move |r| r[at].parse::<f64>().ok()).filter(|v| v.is_finite());
    let average = |at: usize| {
        let (n, sum) = numbers(at).fold((0usize, 0.0), |(n, s), v| (n + 1, s + v));
        (n > 0).then(|| sum / n as f64)
    };
    let mut times: Vec<f64> = numbers(time).filter(|v| *v > 0.0).collect();
    if times.len() < 100 {
        return None;
    }
    times.sort_by(|a, b| b.total_cmp(a));
    let total: f64 = times.iter().sum();
    let low = |share: f64| {
        let n = ((times.len() as f64 * share).ceil() as usize).max(1);
        1000.0 * n as f64 / times[..n].iter().sum::<f64>()
    };
    Some(Frames {
        seconds: total / 1000.0,
        frames: times.len(),
        fps: 1000.0 * times.len() as f64 / total,
        low1: low(0.01),
        low01: low(0.001),
        p99: times[times.len() / 100],
        cpu: cpu.and_then(average),
        gpu: gpu.and_then(average),
        mode: mode.and_then(|m| most_common(rows.iter().map(|r| r[m]))).unwrap_or_default().to_string(),
        ..Frames::default()
    })
}

fn most_common<'a>(items: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut count = std::collections::HashMap::new();
    for i in items {
        *count.entry(i).or_insert(0usize) += 1;
    }
    count.into_iter().max_by_key(|(name, n)| (*n, std::cmp::Reverse(*name))).map(|(name, _)| name)
}

/// Сохранённые замеры, новые в конце.
pub fn history(e: &Engine) -> Vec<Frames> {
    e.read_own(FILE).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(e: &Engine, list: &[Frames]) -> Res {
    let from = list.len().saturating_sub(KEEP);
    e.save_own(FILE, &serde_json::to_string_pretty(&list[from..]).map_err(|x| x.to_string())?)
}

/// Игра запущена: без неё записывать нечего.
pub fn game_running(e: &Engine) -> Res {
    if e.mode() == Mode::Test || crate::sys::process_running(GAME) {
        return Ok(());
    }
    Err("CS2 не запущена. Откройте карту или повтор и начните замер снова".into())
}

/// Замер запущенной игры. `applied` — настройки, которые действуют сейчас.
pub fn measure(e: &Engine, applied: Vec<String>, seconds: u64) -> Res<Vec<Frames>> {
    game_running(e)?;
    let app = downloads::APPS.iter().find(|a| a.id == "presentmon").ok_or("нет PresentMon")?;
    let path = downloads::installed_path(e, app);
    let time = seconds.to_string();
    let args = [
        "--process_name", GAME, "--output_stdout", "--no_console_stats", "--timed", &time, "--terminate_after_timed", "--terminate_on_proc_exit",
        "--session_name", "KazumaOptimizer-Frames", "--stop_existing_session",
    ];
    let csv = e.capture(&path, &Trust { sha256: None, signer: app.signer }, &args)?;
    let mut now = parse(&csv).ok_or("Кадров почти нет: окно CS2 было свёрнуто или игра закрылась")?;
    now.at = local_time();
    now.applied = applied;
    let mut list = history(e);
    list.push(now);
    save(e, &list)?;
    Ok(list)
}

/// Чем отличаются настройки двух замеров: что включено и что возвращено.
pub fn changes(before: &Frames, after: &Frames) -> (Vec<String>, Vec<String>) {
    let only = |a: &Frames, b: &Frames| a.applied.iter().filter(|x| !b.applied.contains(x)).cloned().collect();
    (only(after, before), only(before, after))
}

/// Изменение в процентах.
pub fn percent(before: f64, after: f64) -> f64 {
    if before > 0.0 { 100.0 * (after - before) / before } else { 0.0 }
}

/// Одинаковые условия дают разброс до нескольких процентов: меньшую разницу один замер не доказывает.
pub const NOISE: f64 = 3.0;

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "Application,ProcessID,SwapChainAddress,PresentMode,MsBetweenPresents,MsCPUBusy,MsGPUBusy";

    fn csv(times: &[f64]) -> String {
        let mut t = format!("предупреждение\n{HEAD}\n");
        for ms in times {
            t += &format!("cs2.exe,1,0xA,Hardware: Independent Flip,{ms},{},2.0\n", ms - 1.0);
        }
        // Вторая цепочка вывода и оборванная строка не считаются
        t + "cs2.exe,1,0xB,Composed: Flip,500.0,1.0,1.0\ncs2.exe,1,0xA,Hardw"
    }

    #[test]
    fn frame_times_become_fps_and_lows() {
        // 990 кадров по 4 мс и 10 по 20 мс
        let times: Vec<f64> = (0..1000).map(|i| if i % 100 == 0 { 20.0 } else { 4.0 }).collect();
        let f = parse(&csv(&times)).unwrap();
        assert_eq!((f.frames, f.mode.as_str()), (1000, "Hardware: Independent Flip"));
        assert!((f.fps - 1000.0 * 1000.0 / 4160.0).abs() < 0.01 && (f.seconds - 4.16).abs() < 1e-9);
        assert!((f.low1 - 50.0).abs() < 1e-9 && (f.low01 - 50.0).abs() < 1e-9 && (f.p99 - 4.0).abs() < 1e-9);
        assert_eq!(f.gpu, Some(2.0));
        assert!(parse(&csv(&[4.0; 20])).is_none(), "слишком мало кадров");
        assert!(parse("Ошибка доступа").is_none());
    }

    #[test]
    fn measurement_is_saved_and_compared() {
        let mut sb = crate::engine::tests::Sandbox::new();
        sb.e.fakes.insert("capture".into(), csv(&[4.0; 500]));
        measure(&sb.e, vec!["game.hags=on".into(), "game.timer".into()], 60).unwrap();
        sb.e.fakes.insert("capture".into(), csv(&[2.0; 500]));
        let list = measure(&sb.e, vec!["game.hags=off".into(), "game.timer".into()], 60).unwrap();
        assert_eq!(list, history(&sb.e));
        assert!((percent(list[0].fps, list[1].fps) - 100.0).abs() < 1e-9);
        assert_eq!(changes(&list[0], &list[1]), (vec!["game.hags=off".to_string()], vec!["game.hags=on".to_string()]));
        // Хранятся последние замеры
        save(&sb.e, &vec![list[0].clone(); KEEP + 5]).unwrap();
        assert_eq!(history(&sb.e).len(), KEEP);
    }
}
