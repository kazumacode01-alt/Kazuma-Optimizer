//! Резервные копии исходных значений: %ProgramData%\KazumaOptimizer\state.json.
//! Имена полей сохраняются для чтения существующих резервных копий.

use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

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

    /// Повреждённый файл не теряется: он копируется рядом как state.json.corrupt.
    pub fn load(path: &Path, keep_corrupt: bool) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::empty() };
        match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(s) => s,
            Err(_) => {
                if keep_corrupt {
                    let _ = std::fs::copy(path, path.with_extension("json.corrupt"));
                }
                Self::empty()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("Не удалось сохранить резервные копии: {e}");
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(|e| e.to_string())?).map_err(fail)?;
        std::fs::rename(&tmp, path).map_err(fail)
    }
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
}
