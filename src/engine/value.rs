//! Значения реестра и их запись в state.json.
//!
//! Формат JSON совпадает с версией 2.x: DWord — число, QWord — строка с числом,
//! Binary — строка HEX, MultiString — массив. Поэтому откат работает и для твиков,
//! применённых старой версией на PowerShell.

use serde_json::{Value, json};
use std::borrow::Cow;
use winreg::RegValue;
use winreg::enums::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegData {
    Dword(u32),
    Qword(u64),
    Sz(String),
    ExpandSz(String),
    MultiSz(Vec<String>),
    Binary(Vec<u8>),
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn from_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units)
}

/// Строка до первого нуля: в реестре встречаются значения и без нуля, и с мусором после него.
fn sz(bytes: &[u8]) -> String {
    from_utf16le(bytes).split('\0').next().unwrap_or_default().to_string()
}

impl RegData {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Dword(_) => "DWord",
            Self::Qword(_) => "QWord",
            Self::Sz(_) => "String",
            Self::ExpandSz(_) => "ExpandString",
            Self::MultiSz(_) => "MultiString",
            Self::Binary(_) => "Binary",
        }
    }

    /// `None` — тип, который оптимизатор не умеет восстановить без потерь.
    pub fn from_raw(raw: &RegValue) -> Option<Self> {
        let b = raw.bytes.as_ref();
        Some(match raw.vtype {
            REG_DWORD => Self::Dword(u32::from_le_bytes(b.get(..4)?.try_into().ok()?)),
            REG_QWORD => Self::Qword(u64::from_le_bytes(b.get(..8)?.try_into().ok()?)),
            REG_SZ => Self::Sz(sz(b)),
            REG_EXPAND_SZ => Self::ExpandSz(sz(b)),
            REG_MULTI_SZ => {
                Self::MultiSz(from_utf16le(b).split('\0').filter(|s| !s.is_empty()).map(String::from).collect())
            }
            REG_BINARY => Self::Binary(b.to_vec()),
            _ => return None,
        })
    }

    pub fn to_raw(&self) -> RegValue<'static> {
        let (bytes, vtype) = match self {
            Self::Dword(v) => (v.to_le_bytes().to_vec(), REG_DWORD),
            Self::Qword(v) => (v.to_le_bytes().to_vec(), REG_QWORD),
            Self::Sz(s) => (utf16le(&format!("{s}\0")), REG_SZ),
            Self::ExpandSz(s) => (utf16le(&format!("{s}\0")), REG_EXPAND_SZ),
            Self::MultiSz(list) => {
                let mut s: String = list.iter().map(|x| format!("{x}\0")).collect();
                s.push('\0');
                (utf16le(&s), REG_MULTI_SZ)
            }
            Self::Binary(b) => (b.clone(), REG_BINARY),
        };
        RegValue { bytes: Cow::Owned(bytes), vtype }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Dword(v) => json!(v),
            Self::Qword(v) => json!(v.to_string()),
            Self::Sz(s) | Self::ExpandSz(s) => json!(s),
            Self::MultiSz(list) => json!(list),
            Self::Binary(b) => json!(hex(b)),
        }
    }

    pub fn from_json(kind: &str, v: &Value) -> Option<Self> {
        let text = || match v {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        Some(match kind {
            "DWord" => {
                // PowerShell мог записать и отрицательное число, и строку
                let n = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).or_else(|| text().parse().ok())?;
                Self::Dword(if n < 0 { i32::try_from(n).ok()? as u32 } else { u32::try_from(n).ok()? })
            }
            "QWord" => Self::Qword(text().parse().ok()?),
            "String" => Self::Sz(text()),
            "ExpandString" => Self::ExpandSz(text()),
            "MultiString" => {
                Self::MultiSz(super::state::as_list(v).iter().filter_map(|x| x.as_str().map(String::from)).collect())
            }
            "Binary" => Self::Binary(unhex(&text())?),
            _ => return None,
        })
    }

    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Self::Dword(v) => Some(*v),
            Self::Sz(s) | Self::ExpandSz(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Sz(s) | Self::ExpandSz(s) => Some(s),
            _ => None,
        }
    }
}

impl std::fmt::Display for RegData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dword(v) if *v > 255 => write!(f, "0x{v:X}"),
            Self::Dword(v) => write!(f, "{v}"),
            Self::Qword(v) => write!(f, "{v}"),
            Self::Sz(s) | Self::ExpandSz(s) => write!(f, "\"{s}\""),
            Self::MultiSz(l) => write!(f, "[{}]", l.join("; ")),
            Self::Binary(b) => write!(f, "hex:{}", hex(b)),
        }
    }
}

impl From<u32> for RegData {
    fn from(v: u32) -> Self {
        Self::Dword(v)
    }
}

impl From<&str> for RegData {
    fn from(v: &str) -> Self {
        Self::Sz(v.into())
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let d: Vec<u8> = s.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    let (pairs, rest) = d.as_chunks::<2>();
    rest.is_empty().then(|| pairs.iter().map(|[hi, lo]| hi << 4 | lo).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_and_json_round_trip() {
        for v in [
            RegData::Dword(0xFFFF_FFFF),
            RegData::Qword(u64::MAX),
            RegData::Sz("Привет \\ \"мир\"".into()),
            RegData::ExpandSz("%SystemRoot%\\x".into()),
            RegData::MultiSz(vec!["один".into(), "two".into()]),
            RegData::MultiSz(vec![]),
            RegData::Binary(vec![0x90, 0x12, 0x03, 0x80]),
            RegData::Binary(vec![]),
        ] {
            assert_eq!(RegData::from_raw(&v.to_raw()).as_ref(), Some(&v));
            assert_eq!(RegData::from_json(v.kind(), &v.to_json()).as_ref(), Some(&v));
        }
    }

    #[test]
    fn reads_values_written_by_powershell() {
        assert_eq!(RegData::from_json("DWord", &json!(-1)), Some(RegData::Dword(u32::MAX)));
        assert_eq!(RegData::from_json("DWord", &json!("24")), Some(RegData::Dword(24)));
        // Массив из одной строки PowerShell 5.1 иногда сохраняет как строку или как {value, Count}
        let one = Some(RegData::MultiSz(vec!["?:\\pagefile.sys".into()]));
        assert_eq!(RegData::from_json("MultiString", &json!("?:\\pagefile.sys")), one);
        assert_eq!(RegData::from_json("MultiString", &json!({"value": ["?:\\pagefile.sys"], "Count": 1})), one);
    }
}
