//! Инструменты со своими страницами и Autoruns. Сами инструменты — в модуле `tools`.

use super::*;
use crate::engine::Mode;
use crate::tools::autostart;
use std::path::PathBuf;

/// Папка для скачанных программ: рядом с KazumaOptimizer.exe.
pub fn programs_dir_live() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("MyProgramsEXE"))).unwrap_or_else(|| PathBuf::from("MyProgramsEXE"))
}

pub fn programs_dir(e: &Engine) -> PathBuf {
    if e.mode() == Mode::Test { e.data_dir().join("MyProgramsEXE") } else { programs_dir_live() }
}

fn autoruns_path(e: &Engine) -> PathBuf {
    programs_dir(e).join(r"Autoruns\Autoruns64.exe")
}

fn open_autoruns(e: &mut Engine) -> Res {
    let exe = autoruns_path(e);
    if e.mode() != Mode::Test && !exe.is_file() {
        return Err("Программа Autoruns ещё не скачана.".into());
    }
    // Без аргументов: текущая версия не знает ключа -accepteula и вместо окна показывает справку
    e.start_program(&exe, &[])?;
    autostart::remember(e)
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::Tools, id, title);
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
            summary: "Приложения, которые ставит Windows: что установлено, осталось и удалено",
            details: "Страница проверяет все приложения и компоненты, которые Windows ставит сама: пакеты Microsoft \
                      Store, подготовленные для новых пользователей копии, OneDrive, Edge и дополнительные компоненты. \
                      Удаляются только отмеченные.",
            ..t("tool.removeapps", "Удаление приложений")
        },
        Tweak {
            kind: Kind::Page(Tool::Downloads),
            summary: "Chrome, Steam, Faceit, 7-Zip, NVCleanstall, Profile Inspector и другие",
            details: "Сохраняет установщики в папку MyProgramsEXE рядом с программой. У каждого файла проверяется \
                      цифровая подпись издателя или опубликованная контрольная сумма, непроверенный файл удаляется. \
                      Для больших файлов используется загрузка в 8 потоков.",
            ..t("tool.installapps", "Скачивание программ")
        },
        Tweak {
            kind: Kind::Action,
            impact: Impact::Medium,
            app: Some("autoruns"),
            summary: "Программы, службы и задачи, которые запускаются вместе с Windows",
            details: "Установленные программы добавляют себя в автозагрузку, поэтому её стоит просматривать после каждой \
                      установки. В Autoruns вкладки Logon, Scheduled Tasks и Services показывают записи автозагрузки, \
                      задачи и службы. Снятая отметка отключает запись, поставленная — включает снова.",
            choices: vec![ch("open", "Открыть Autoruns", "открыть").rec()],
            apply: Some(|e, _, _| open_autoruns(e)),
            status: Some(|e, _| Status::new(State::Info, autostart::summary(e))),
            note: Some(|e, _| Some(autostart::note(e))),
            ..t("tool.autoruns", "Автозагрузка (Autoruns)")
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Sandbox;

    /// Autoruns 14.31 на любой неизвестный ключ отвечает окном «Usage» вместо списка.
    #[test]
    fn autoruns_starts_without_arguments_and_remembers_the_entries() {
        const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let mut sb = Sandbox::new();
        let (e, s) = (&mut sb.e, Sys::sample());
        let t = tweaks().into_iter().find(|t| t.id == "tool.autoruns").unwrap();
        e.set_reg(RUN, "Steam", "steam.exe").unwrap();
        assert_eq!(status(&t, e, &s).text, "ещё не проверялась");
        apply(&t, Some("open"), e, &s).unwrap();
        let started = e.calls.iter().find(|c| c.starts_with("START")).unwrap();
        assert!(started.ends_with("Autoruns64.exe"), "{started}");
        assert!(status(&t, e, &s).text.starts_with("проверена"));
        // Новая программа добавила себя в автозагрузку
        e.set_reg(RUN, "Discord", "discord.exe").unwrap();
        assert_eq!(status(&t, e, &s).text, "новых записей: 1");
        assert!((t.note.unwrap())(e, &s).unwrap().contains("Discord"));
    }
}
