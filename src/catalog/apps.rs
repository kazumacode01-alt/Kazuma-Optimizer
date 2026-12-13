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
            summary: "Таблица служб: рекомендуемые к отключению и наборы «вернуть как было»",
            details: "Совет автора LLC: отключать нужно только службы, которые тратят процессор или точно не нужны — \
                      число процессов и занятая ими память на производительность не влияют. Таблица делит службы на \
                      рекомендуемые к отключению, остальные и критические, которые трогать нельзя. Наборы \
                      «Исправления» возвращают службы, если перестали работать Bluetooth, камера, принтер или VPN. \
                      Все изменения сохраняются и возвращаются кнопкой «Вернуть как было».",
            ..t("tool.services", "Службы Windows")
        },
        Tweak {
            kind: Kind::Page(Tool::RemoveApps),
            irreversible: true,
            summary: "Встроенные приложения, Edge и OneDrive — по вашему выбору",
            details: "Список установленных приложений Microsoft Store с отметками: что удалить, решаете вы. Магазин, \
                      установщик приложений, Терминал, Блокнот, «Ножницы», кодеки, WebView2 и панели драйверов \
                      сохраняются всегда. Отдельно — удаление Microsoft Edge (WebView2 для игр и лаунчеров остаётся) и \
                      OneDrive. Неиспользуемое приложение FPS не отнимает: выигрыш в том, что исчезают его фоновые \
                      задачи и обновления. Вернуть приложения можно только из Store.",
            ..t("tool.removeapps", "Удаление встроенных приложений")
        },
        Tweak {
            kind: Kind::Page(Tool::Downloads),
            summary: "Chrome, Steam, Faceit, 7-Zip, NVCleanstall, Profile Inspector и другие",
            details: "Скачивает установщики в папку MyProgramsEXE рядом с программой. Большие файлы качаются в \
                      8 потоков — быстрее там, где провайдер режет скорость одного соединения. Файл проверяется: \
                      страница с ошибкой вместо программы не сохраняется.",
            ..t("tool.installapps", "Скачивание программ")
        },
        Tweak {
            kind: Kind::Action,
            impact: Impact::Medium,
            summary: "Отключить лишнюю автозагрузку программ",
            details: "Совет автора LLC: в Autoruns отключите автозапуск ненужных программ (вкладки Logon, Scheduled \
                      Tasks, Services), чтобы они не тратили процессор в фоне. Записи Microsoft не трогайте — включите \
                      Options → Hide Windows Entries. Галочка снимается без удаления, её можно вернуть. Autoruns \
                      скачается сам, если его ещё нет.",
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
