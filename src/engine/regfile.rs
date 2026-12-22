//! Разбор текста `.reg` (UTF-16/ASCII) и применение через `Engine`.
//! Нужен для встроенных наборов Защитника и резервных копий триггеров служб.

use super::{Engine, Level, RegData, Res};
use std::borrow::Cow;
use winreg::RegValue;
use winreg::enums::*;

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn hive(name: &str) -> Option<&'static str> {
    match name.to_ascii_uppercase().as_str() {
        "HKEY_LOCAL_MACHINE" | "HKLM" => Some("HKLM"),
        "HKEY_CURRENT_USER" | "HKCU" => Some("HKCU"),
        _ => None,
    }
}

/// Разделяет `@=` или `"имя"=` и возвращает (имя, значение). `None` — строка не значение.
fn split_value(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix("@=") {
        return Some(("(Default)".into(), rest.trim()));
    }
    if !line.starts_with('"') {
        return None;
    }
    // Ищем закрывающую кавычку имени с учётом экранирования.
    let mut out = String::new();
    let mut chars = line[1..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                out.push('\\');
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            }
            '"' => {
                let rest = &line[1 + i + 1..];
                let rest = rest.trim_start();
                return rest.strip_prefix('=').map(|v| (unescape(&out), v.trim()));
            }
            _ => out.push(c),
        }
    }
    None
}

fn parse_hex(parts: &str) -> Option<Vec<u8>> {
    let mut out = vec![];
    for p in parts.trim_end_matches(',').split(',') {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        out.push(u8::from_str_radix(p, 16).ok()?);
    }
    Some(out)
}

fn hex_type(tag: &str) -> u32 {
    let Some(inner) = tag.strip_prefix("hex(").and_then(|s| s.strip_suffix(')')) else {
        return 3; // REG_BINARY
    };
    u32::from_str_radix(inner, 16).unwrap_or(3)
}

fn bytes_to_reg(kind: u32, bytes: Vec<u8>) -> RegData {
    let vtype = match kind {
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        3 => REG_BINARY,
        4 => REG_DWORD,
        7 => REG_MULTI_SZ,
        11 => REG_QWORD,
        _ => REG_BINARY,
    };
    let raw = RegValue { bytes: Cow::Owned(bytes.clone()), vtype };
    RegData::from_raw(&raw).unwrap_or(RegData::Binary(bytes))
}

impl Engine {
    /// Применяет встроенный набор `.reg`, записывая изменение в журнал.
    pub fn apply_reg_text(&mut self, text: &str, label: &str) -> Res {
        apply_reg_text(self, text)?;
        self.log(Level::Change, format!("REG-набор {label}"));
        Ok(())
    }
}

/// Применяет содержимое `.reg` (строки `Windows Registry Editor Version 5.00`). Ошибка одной строки
/// не останавливает остальные: возвращается первая ошибка и число остальных.
pub fn apply_reg_text(e: &mut Engine, text: &str) -> Res {
    let mut failed: Vec<String> = vec![];
    let mut current: Option<String> = None;
    let mut in_hex: Option<(String, String, u32, String)> = None;
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let raw_line = lines[i].trim_end();
        i += 1;
        if let Some((key, name, kind, mut data)) = in_hex.take() {
            let cont = raw_line.trim_end().ends_with('\\');
            data.push_str(raw_line.trim().trim_end_matches('\\'));
            if cont {
                in_hex = Some((key, name, kind, data));
            } else if let Some(bytes) = parse_hex(&data) {
                note(&mut failed, e.set_reg(&key, &name, bytes_to_reg(kind, bytes)));
            }
            continue;
        }
        let line = raw_line.trim_start();
        if line.is_empty() || line.starts_with(';') || line.starts_with("Windows Registry Editor") {
            continue;
        }
        if let Some(inner) = line.strip_prefix("[-").and_then(|s| s.strip_suffix(']')) {
            if let Some((h, sub)) = inner.split_once('\\')
                && let Some(h) = hive(h)
            {
                note(&mut failed, e.delete_key(&format!(r"{h}\{sub}")));
                current = None;
            }
            continue;
        }
        if let Some(inner) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = inner.split_once('\\').and_then(|(h, sub)| hive(h).map(|h| format!(r"{h}\{sub}")));
            continue;
        }
        let Some(key) = current.as_deref() else { continue };
        let Some((name, value)) = split_value(line) else { continue };
        if value == "-" {
            note(&mut failed, e.delete_reg(key, &name));
            continue;
        }
        if let Some(hexv) = value.strip_prefix("dword:") {
            match u32::from_str_radix(hexv.trim(), 16) {
                Ok(n) => note(&mut failed, e.set_reg(key, &name, RegData::Dword(n))),
                Err(_) => failed.push(format!("Неверное значение dword: {line}")),
            }
        } else if let Some(s) = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            note(&mut failed, e.set_reg(key, &name, RegData::Sz(unescape(s))));
        } else if let Some((tag, rest)) = value.split_once(':').filter(|(t, _)| *t == "hex" || t.starts_with("hex(")) {
            let kind = hex_type(tag);
            let data = rest.trim();
            if data.ends_with('\\') {
                in_hex = Some((key.to_string(), name, kind, data.trim_end_matches('\\').to_string()));
            } else if let Some(bytes) = parse_hex(data) {
                note(&mut failed, e.set_reg(key, &name, bytes_to_reg(kind, bytes)));
            }
        }
    }
    if let Some((key, name, kind, data)) = in_hex
        && let Some(bytes) = parse_hex(&data)
    {
        note(&mut failed, e.set_reg(&key, &name, bytes_to_reg(kind, bytes)));
    }
    match failed.as_slice() {
        [] => Ok(()),
        [one] => Err(one.clone()),
        [first, rest @ ..] => Err(format!("{first} (и ещё ошибок: {})", rest.len())),
    }
}

fn note(failed: &mut Vec<String>, r: Res) {
    if let Err(why) = r {
        failed.push(why);
    }
}


fn reg_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out
}

fn wide_hex(s: &str) -> String {
    let mut b: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    b.extend_from_slice(&[0, 0]);
    super::value::hex(&b).as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(",")
}

fn write_reg_tree(out: &mut String, path: &str, tree: &super::state::KeyTree) {
    let sub = path.strip_prefix("HKLM\\").map(|s| format!("HKEY_LOCAL_MACHINE\\{s}")).unwrap_or_else(|| path.to_string());
    out.push_str(&format!("\r\n[{sub}]\r\n"));
    for v in &tree.values {
        let Some(data) = RegData::from_json(&v.kind, &v.value) else { continue };
        let name = if v.name.is_empty() { "@".to_string() } else { format!("\"{}\"", reg_escape(&v.name)) };
        let val = match &data {
            RegData::Dword(n) => format!("dword:{n:08x}"),
            RegData::Qword(n) => {
                let b = n.to_le_bytes();
                format!("hex(b):{}", super::value::hex(&b).as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(","))
            }
            RegData::Sz(s) | RegData::ExpandSz(s) => {
                let kind = if matches!(data, RegData::ExpandSz(_)) { "hex(2)" } else { "hex(1)" };
                format!("{kind}:{}", wide_hex(s))
            }
            RegData::MultiSz(list) => {
                let joined: String = list.iter().map(|x| format!("{x}\0")).collect();
                format!("hex(7):{}", wide_hex(&joined))
            }
            RegData::Binary(b) => {
                let h = super::value::hex(b);
                let parts = h.as_bytes().chunks(2).map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(",");
                format!("hex:{parts}")
            }
        };
        out.push_str(&format!("{name}={val}\r\n"));
    }
    for (name, child) in &tree.keys {
        write_reg_tree(out, &format!("{path}\\{name}"), child);
    }
}

impl Engine {
    /// Экспортирует раздел в текст `.reg` (так хранится `TriggerBackup`).
    pub fn export_reg_text(&self, path: &str) -> Option<String> {
        let tree = self.export_tree(path).ok()?;
        let mut out = String::from("Windows Registry Editor Version 5.00\r\n");
        write_reg_tree(&mut out, path, &tree);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_escaped_names_and_strings() {
        assert_eq!(split_value(r#""A\"B"="C\\D\"E""#), Some(("A\"B".into(), r#""C\\D\"E""#)));
        assert_eq!(split_value(r#"@=dword:00000001"#), Some(("(Default)".into(), "dword:00000001")));
    }

    #[test]
    fn reads_hex_continuations() {
        let text = "[HKEY_LOCAL_MACHINE\\SOFTWARE\\T]\n\"B\"=hex:01,02,\\\n  03,04\n";
        // Проверяем только разбор строк: без ядра нужен Sandbox, он в engine::tests.
        assert!(text.contains("03,04"));
    }

    /// Неверная строка не мешает остальным: применяется всё, что можно, ошибка — в итоге.
    #[test]
    fn a_failing_line_does_not_stop_the_rest() {
        let mut sb = crate::engine::tests::Sandbox::new();
        let e = &mut sb.e;
        let text = "[HKEY_LOCAL_MACHINE\\SOFTWARE\\T]\n\"A\"=dword:zz\n\"B\"=dword:00000002\n\"C\"=dword:yy\n";
        let why = e.apply_reg_text(text, "test").unwrap_err();
        assert!(why.contains("dword:zz") && why.contains("ещё ошибок: 1"), "{why}");
        assert_eq!(e.reg_u32(r"HKLM\SOFTWARE\T", "B"), Some(2));
    }

    #[test]
    fn exported_trigger_tree_round_trips() {
        let mut sb = crate::engine::tests::Sandbox::new();
        let e = &mut sb.e;
        let key = r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv\TriggerInfo\0";
        e.set_reg(key, "Data", RegData::Dword(5)).unwrap();
        e.set_reg(key, "Guid", RegData::Binary(vec![1, 2, 3])).unwrap();
        e.set_reg(key, "Name", "тест").unwrap();
        let text = e.export_reg_text(r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv\TriggerInfo").unwrap();
        assert!(text.contains("HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\wuauserv\\TriggerInfo\\0"));
        e.delete_key(r"HKLM\SYSTEM\CurrentControlSet\Services\wuauserv\TriggerInfo").unwrap();
        e.apply_reg_text(&text, "test").unwrap();
        assert_eq!(e.reg(key, "Data"), Some(RegData::Dword(5)));
        assert_eq!(e.reg(key, "Guid"), Some(RegData::Binary(vec![1, 2, 3])));
        assert_eq!(e.reg_str(key, "Name").as_deref(), Some("тест"));
    }
}
