//! Раздел «Приложения и службы». Сами инструменты — в модуле `tools`.

use super::*;
use crate::engine::Mode;
use std::path::PathBuf;

/// Папка для скачанных программ: рядом с KazumaOptimizer.exe.
pub fn programs_dir_live() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("MyProgramsEXE"))).unwrap_or_else(|| PathBuf::from("MyProgramsEXE"))
}

pub fn programs_dir(e: &Engine) -> PathBuf {
    if e.mode() == Mode::Test { e.data_dir().join("MyProgramsEXE") } else { programs_dir_live() }
}

pub fn autoruns_path(e: &Engine) -> PathBuf {
    programs_dir(e).join(r"Autoruns\Autoruns64.exe")
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Apps, id, title);
    vec![
        Tweak {
            kind: Kind::Page(Tool::Services),
            impact: Impact::Medium,
            summary: "Тип запуска, групповое отключение и восстановление служб",
            details: "Таблица показывает системное имя, состояние и тип запуска службы. Наборы «Исправления» включают \
                      службы для Bluetooth, камеры, принтера, VPN и других функций. Исходные значения доступны в разделе \
                      «Вернуть как было».",
            ..t("tool.services", "Службы Windows")
        },
        Tweak {
            kind: Kind::Page(Tool::RemoveApps),
            irreversible: true,
            summary: "Выбор приложений Microsoft Store, Edge и OneDrive",
            details: "Удаляет отмеченные приложения. Edge и OneDrive выбираются отдельно. Компонент WebView2 остаётся в \
                      системе. Для возврата приложения нужна повторная установка.",
            ..t("tool.removeapps", "Удаление встроенных приложений")
        },
        Tweak {
            kind: Kind::Page(Tool::Downloads),
            summary: "Chrome, Steam, Faceit, 7-Zip, NVCleanstall, Profile Inspector и другие",
            details: "Сохраняет установщики в папку MyProgramsEXE рядом с программой и проверяет тип файла. Для больших \
                      файлов используется загрузка в 8 потоков.",
            ..t("tool.installapps", "Скачивание программ")
        },
        Tweak {
            kind: Kind::Action,
            impact: Impact::Medium,
            summary: "Управление автозагрузкой программ через Autoruns",
            details: "Вкладки Logon, Scheduled Tasks и Services показывают записи автозагрузки, задачи и службы. Снятие \
                      отметки отключает запись с возможностью повторного включения. При первом запуске программа скачает \
                      Autoruns.",
            choices: vec![ch("open", "Открыть Autoruns", "открыть").rec()],
            apply: Some(|e, _, _| {
                let exe = autoruns_path(e);
                if e.mode() != Mode::Test && !exe.is_file() {
                    crate::tools::downloads::fetch_app(e, "autoruns", &|_, _| {})?;
                }
                if e.mode() != Mode::Test && !exe.is_file() {
                    return Err("Не удалось скачать Autoruns.".into());
                }
                e.start_program(&exe, &["-accepteula"])
            }),
            note: Some(|e, _| Some(if autoruns_path(e).is_file() { "Autoruns скачан.".into() } else { "Autoruns ещё не скачан — скачается при открытии.".into() })),
            ..t("tool.autoruns", "Автозагрузка (Autoruns)")
        },
    ]
}
