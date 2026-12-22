//! Резервные копии исходных значений: %ProgramData%\KazumaOptimizer\state.json.
//! Имена полей сохраняются для чтения существующих резервных копий.

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct State {
    pub version: u32,
    #[serde(deserialize_with = "or_default")]
    pub records: BTreeMap<String, Record>,
    #[serde(deserialize_with = "or_default")]
    pub flags: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct Record {
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub title: String,
    pub choice: Option<String>,
    pub applied_at: Option<String>,
    #[serde(deserialize_with = "list")]
    pub registry: Vec<RegBackup>,
    #[serde(deserialize_with = "list")]
    pub created_keys: Vec<String>,
    #[serde(deserialize_with = "list")]
    pub deleted_keys: Vec<DeletedKey>,
    #[serde(deserialize_with = "list")]
    pub services: Vec<ServiceBackup>,
    #[serde(deserialize_with = "list")]
    pub bcd: Vec<BcdBackup>,
    #[serde(deserialize_with = "list")]
    pub tasks: Vec<TaskBackup>,
    #[serde(deserialize_with = "list")]
    pub files: Vec<FileBackup>,
    #[serde(deserialize_with = "or_default")]
    pub data: Map<String, Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct RegBackup {
    pub id: String,
    pub path: String,
    pub name: String,
    pub existed: bool,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub value: Value,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct DeletedKey {
    pub path: String,
    pub tree: KeyTree,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct KeyTree {
    #[serde(deserialize_with = "list")]
    pub values: Vec<TreeValue>,
    #[serde(deserialize_with = "or_default")]
    pub keys: BTreeMap<String, KeyTree>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct TreeValue {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub value: Value,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct ServiceBackup {
    pub name: String,
    pub start: u32,
    #[serde(default)]
    pub delayed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct BcdBackup {
    pub name: String,
    pub existed: bool,
    #[serde(default)]
    pub value: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct TaskBackup {
    pub path: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct FileBackup {
    pub path: String,
    pub backup: String,
    #[serde(default)]
    pub restore: bool,
}

/// PowerShell 5.1 пишет пустой список как null, список из одного элемента — иногда как сам элемент,
/// а вложенный массив — как {"value": [...], "Count": n}.
pub fn as_list(v: &Value) -> Vec<Value> {
    match v {
        Value::Null => vec![],
        Value::Array(a) => a.iter().filter(|x| !x.is_null()).cloned().collect(),
        Value::Object(o) if o.len() == 2 && o.contains_key("value") && o.contains_key("Count") => as_list(&o["value"]),
        Value::Object(o) if o.is_empty() => vec![],
        other => vec![other.clone()],
    }
}

fn list<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let v = Value::deserialize(d)?;
    as_list(&v).into_iter().map(|x| serde_json::from_value(x).map_err(serde::de::Error::custom)).collect()
}

fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

impl State {
    pub fn empty() -> Self {
        Self { version: 1, ..Self::default() }
    }

    /// Читает файл. Если он повреждён или пропал, берётся предыдущая копия (state.json.bak). Повреждённый файл
    /// не теряется: он копируется рядом как state.json.corrupt-<время>. Режим просмотра (`repair` = false)
    /// файлы не трогает.
    ///
    /// Второе значение — что произошло, текст для человека. `Err` — файл есть, но Windows его не отдала: начать
    /// с пустого состояния нельзя, первая же запись стёрла бы все исходные значения.
    pub fn load(path: &Path, repair: bool) -> Result<(Self, Option<String>), String> {
        let missing = match read(path) {
            Read::Good(s) => return Ok((s, None)),
            Read::Denied(why) => return Err(format!("Файл исходных значений {} не прочитан: {why}", path.display())),
            Read::Missing => true,
            Read::Broken => false,
        };
        let mut what = "Файл исходных значений state.json пропал".to_string();
        if !missing {
            what = "Файл исходных значений state.json повреждён".into();
            if repair {
                let stamp = super::system::local_time().replace(['-', ':'], "").replace('T', "-");
                let copy = path.with_extension(format!("json.corrupt-{stamp}"));
                if std::fs::copy(path, &copy).is_ok() {
                    what += &format!(", его копия — {}", copy.display());
                }
            }
        }
        // Между двумя переименованиями в `save` файла нет, а новый уже записан целиком
        for previous in [tmp_path(path), bak_path(path)] {
            let Read::Good(s) = read(&previous) else { continue };
            if repair {
                // Повреждённый файл не должен занять место предыдущей копии при следующей записи
                s.write(path)?;
            }
            return Ok((s, Some(format!("{what}. Взята предыдущая копия: в ней нет только последнего изменения."))));
        }
        // Первый запуск: ни файла, ни копий
        let lost = (!missing).then(|| format!("{what}. Предыдущей копии нет: «Вернуть как было» вернёт значения Windows, а не ваши."));
        Ok((Self::empty(), lost))
    }

    /// Сохраняет состояние; прежний файл остаётся рядом как state.json.bak.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let tmp = self.write_tmp(path)?;
        // Прежний файл уже на диске целиком: переименование не пишет данные заново. Без него сохраняемся всё равно
        let _ = std::fs::rename(path, bak_path(path));
        std::fs::rename(&tmp, path).map_err(fail)
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        std::fs::rename(self.write_tmp(path)?, path).map_err(fail)
    }

    fn write_tmp(&self, path: &Path) -> Result<PathBuf, String> {
        let tmp = tmp_path(path);
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Данные попадают на диск до замены файла: иначе после сбоя Windows вместо копий останутся нули
        std::fs::File::create(&tmp).and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all())).map_err(fail)?;
        Ok(tmp)
    }
}

fn fail(e: std::io::Error) -> String {
    format!("Не удалось сохранить резервные копии: {e}")
}

fn tmp_path(path: &Path) -> PathBuf {
    path.with_extension("json.tmp")
}

fn bak_path(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

enum Read {
    Good(State),
    Missing,
    Broken,
    /// Файл есть, но не открывается: нет доступа, занят другой программой, ошибка диска.
    Denied(std::io::Error),
}

fn read(path: &Path) -> Read {
    let mut tries = 0;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(b) => break b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
            // Файл на мгновение занят: антивирус или второй поток, который читает состояние
            Err(_) if tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Read::Denied(e),
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_or(Read::Broken, Read::Good)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_single_objects_and_null_lists_in_state() {
        let s: State = serde_json::from_str(
            r#"{"Version":1,"Flags":null,"Records":{"game.hags":{"Id":"game.hags","Title":"HAGS","Choice":"on",
            "AppliedAt":"2026-12-01T10:00:00","CreatedKeys":null,"Services":{"Name":"DiagTrack","Start":2,"Delayed":false},
            "Registry":[{"Id":"hklm\\x|hwschmode","Path":"HKLM\\X","Name":"HwSchMode","Existed":true,"Kind":"DWord","Value":1}],
            "Tasks":[],"Bcd":[{"Name":"hypervisorlaunchtype","Existed":false,"Value":null}],
            "DeletedKeys":[{"Path":"HKLM\\Y","Tree":{"Values":[],"Keys":{"0":{"Values":{"Name":"A","Kind":"DWord","Value":3},"Keys":{}}}}}],
            "Files":[],"Data":{}}}}"#,
        )
        .unwrap();
        let r = &s.records["game.hags"];
        assert_eq!(r.services[0].name, "DiagTrack");
        assert!(r.created_keys.is_empty() && !r.bcd[0].existed);
        assert_eq!(r.deleted_keys[0].tree.keys["0"].values[0].kind, "DWord");
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("KazumaOptimizer.State.{}.{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn with(ids: &[&str]) -> State {
        let records = ids.iter().map(|id| (id.to_string(), Record { id: id.to_string(), ..Default::default() })).collect();
        State { records, ..State::empty() }
    }

    fn ids(s: &State) -> Vec<&str> {
        s.records.keys().map(String::as_str).collect()
    }

    /// Файл испорчен или пропал: исходные значения берутся из предыдущей копии, и новая запись её не портит.
    #[test]
    fn damaged_and_missing_state_comes_back_from_the_previous_copy() {
        let dir = folder("damaged");
        let path = dir.join("state.json");
        assert!(matches!(State::load(&path, true), Ok((s, None)) if s.records.is_empty()), "первый запуск");
        with(&["a"]).save(&path).unwrap();
        with(&["a", "b"]).save(&path).unwrap();
        let (s, notice) = State::load(&path, true).unwrap();
        assert_eq!((ids(&s), notice), (vec!["a", "b"], None));

        // После сбоя Windows вместо данных бывают нули
        std::fs::write(&path, [0u8; 64]).unwrap();
        let (s, notice) = State::load(&path, false).unwrap();
        assert_eq!(ids(&s), ["a"]);
        assert!(notice.unwrap().contains("повреждён"));
        assert_eq!(std::fs::read(&path).unwrap(), [0u8; 64], "режим просмотра ничего не чинит");
        assert_eq!(ids(&State::load(&path, true).unwrap().0), ["a"]);
        assert!(State::load(&path, true).unwrap().1.is_none(), "файл уже исправлен");
        assert_eq!(ids(&State::load(&bak_path(&path), false).unwrap().0), ["a"], "предыдущая копия цела");
        let kept = std::fs::read_dir(&dir).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains("corrupt-")).count();
        assert_eq!(kept, 1, "испорченный файл сохранён");

        std::fs::remove_file(&path).unwrap();
        let (s, notice) = State::load(&path, true).unwrap();
        assert_eq!(ids(&s), ["a"]);
        assert!(notice.unwrap().contains("пропал") && path.is_file());

        // Копии нет: состояние пустое, и человек об этом узнаёт
        std::fs::remove_file(bak_path(&path)).unwrap();
        std::fs::write(&path, "{").unwrap();
        let (s, notice) = State::load(&path, true).unwrap();
        assert!(s.records.is_empty() && notice.unwrap().contains("Предыдущей копии нет"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Файл есть, но не открывается: пустое состояние стёрло бы его при первой же записи.
    #[test]
    fn a_locked_state_file_is_an_error_and_not_an_empty_state() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("locked");
        let path = dir.join("state.json");
        with(&["a"]).save(&path).unwrap();
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        assert!(State::load(&path, true).is_err());
        assert!(crate::engine::Engine::new(crate::engine::Mode::Test, &dir).is_err());
        let view = crate::engine::Engine::new(crate::engine::Mode::ReadOnly, &dir).unwrap();
        assert!(view.state_notice().is_some());
        drop(lock);
        assert_eq!(ids(&State::load(&path, true).unwrap().0), ["a"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
