//! Пункты, которых больше нет в каталоге. Страница «Вернуть как было» показывает только пункты каталога,
//! поэтому их записи в state.json разбираются при запуске: ядро возвращает сохранённые реестр, службы,
//! задачи, загрузчик и файлы.

use super::*;

/// Итог разбора: названия пунктов.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Исходные значения возвращены.
    pub restored: Vec<String>,
    /// Часть настроек пункт менял своим кодом. Ядро их не знает: исходные значения записаны в журнал.
    pub manual: Vec<String>,
    /// Название и причина. Запись остаётся до следующего запуска.
    pub errors: Vec<(String, String)>,
}

/// Разбирает записи пунктов, которых нет в `tweaks`.
pub fn restore(e: &mut Engine, tweaks: &[Tweak]) -> Outcome {
    let gone: Vec<Record> = e.records().filter(|r| tweaks.iter().all(|t| t.id != r.id)).cloned().collect();
    let mut out = Outcome::default();
    for rec in gone {
        let title = if rec.title.is_empty() { rec.id.clone() } else { rec.title };
        e.log(Level::Info, format!("=== Откат пункта, которого больше нет в программе: {title}"));
        match e.restore(&rec.id, |_, _| Ok(())) {
            Ok(()) => {
                if !rec.data.is_empty() {
                    let data = serde_json::Value::Object(rec.data);
                    e.log(Level::Warn, format!("{title}: часть настроек верните вручную, исходные значения: {data}"));
                    out.manual.push(title.clone());
                }
                e.log(Level::Ok, format!("Откат выполнен: {title}"));
                out.restored.push(title);
            }
            Err(why) => {
                e.log(Level::Error, format!("{title}: {why}"));
                out.errors.push((title, why));
            }
        }
    }
    // Нужна ли перезагрузка, знал только сам пункт
    e.reboot_needed |= !out.restored.is_empty();
    out
}
