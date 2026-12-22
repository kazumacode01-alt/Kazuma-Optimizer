//! Права доступа и TrustedInstaller: запрет записи для разделов реестра, служб, задач и файлов.
//!
//! В Test операции пишутся в `calls` и `fakes`, в Live идут через Win32 (с имперсонацией
//! TrustedInstaller, если администратору не хватает прав).

use super::state::RegBackup;
use super::{Engine, Level, Mode, RegData, Res, system_root};
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) const TI_SID: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
const DENY_MASK: &str = "DCLCWPSDWDWO";

pub(crate) const ALLOW_SDDL: &str = "O:BAD:PAI(A;OICI;KA;;;BA)(A;OICI;KA;;;SY)(A;OICI;KR;;;BU)(A;OICI;KR;;;LS)(A;OICI;KR;;;NS)(A;OICI;KR;;;AC)";
pub(crate) const RESTORE_ALLOW_SDDL: &str = ALLOW_SDDL;

pub(crate) fn deny_sddl(extra_sid: Option<&str>) -> String {
    let mut s = format!(
        "O:BAD:PAI(D;OICI;{DENY_MASK};;;SY)(D;OICI;{DENY_MASK};;;{TI_SID})(D;OICI;{DENY_MASK};;;LS)(D;OICI;{DENY_MASK};;;NS)(A;OICI;KA;;;BA)(A;OICI;KR;;;SY)(A;OICI;KR;;;BU)(A;OICI;KR;;;LS)(A;OICI;KR;;;NS)(A;OICI;KR;;;AC)"
    );
    if let Some(sid) = extra_sid {
        s.push_str(&format!("(D;OICI;{DENY_MASK};;;{sid})"));
    }
    s
}

pub(crate) fn sddl_has_deny(sddl: &str, sid: &str) -> bool {
    let suffix = format!(";;;{sid}");
    let mut rest = sddl;
    while let Some(pos) = rest.find("(D;") {
        let tail = &rest[pos + 1..];
        let Some(end) = tail.find(')') else { break };
        let ace = &tail[..end];
        if ace.ends_with(&suffix) {
            return true;
        }
        rest = &tail[end + 1..];
    }
    false
}

/// SDDL службы для записи в реестр (`Services\<svc>\Security`): владелец SYG:SY и
/// обобщённое GA раскрыто в SERVICE_ALL_ACCESS — иначе SCM отвергает дескриптор (1338).
pub(crate) fn registry_service_sddl(sddl: &str) -> String {
    let expanded = sddl.replace(";GA;", ";CCDCLCSWRPWPDTLOCRSDRCWDWO;");
    let Some(d) = expanded.find("D:") else { return expanded };
    if expanded.starts_with("O:") { expanded } else { format!("O:SYG:SY{}", &expanded[d..]) }
}

const WU_LIKE: &str = "D:(A;;CCLCSWRPLORC;;;AU)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)S:(AU;FA;CCDCLCSWRPWPDTLOSDRCWDWO;;;WD)";
const DEFAULT_SERVICE_SDDL: &str = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)";
const BITS_SDDL: &str = "D:(A;CI;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)S:(AU;SAFA;WDWO;;;BA)";
const DOSVC_SDDL: &str = "D:(A;;0x0002009D;;;AU)(A;;0x000F01FF;;;BA)(A;;0x000F01FF;;;SY)(A;;0x00020022;;;S-1-5-80-3055155277-3816794035-3994065555-2874236192-2193176987)S:(AU;FA;0x000F01FF;;;WD)";

/// SID службы: SHA-1 от имени в верхнем регистре в UTF-16 LE, пять u32 little-endian в S-1-5-80-…
pub(crate) fn service_sid(name: &str) -> String {
    fn sha1(data: &[u8]) -> [u8; 20] {
        let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.as_chunks::<64>().0 {
            let mut w = [0u32; 80];
            for (i, b) in chunk.as_chunks::<4>().0.iter().enumerate() {
                w[i] = u32::from_be_bytes(*b);
            }
            for i in 16..80 {
                w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
            }
            let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
            for (i, &wi) in w.iter().enumerate() {
                let (f, k) = match i {
                    0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                    20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                    40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                    _ => (b ^ c ^ d, 0xCA62_C1D6),
                };
                let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
                e = d;
                d = c;
                c = b.rotate_left(30);
                b = a;
                a = t;
            }
            for (x, v) in h.iter_mut().zip([a, b, c, d, e]) {
                *x = x.wrapping_add(v);
            }
        }
        let mut out = [0u8; 20];
        for (i, v) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }
    let utf16: Vec<u8> = name.to_ascii_uppercase().encode_utf16().flat_map(u16::to_le_bytes).collect();
    let h = sha1(&utf16);
    let r = |i: usize| u32::from_le_bytes([h[i * 4], h[i * 4 + 1], h[i * 4 + 2], h[i * 4 + 3]]);
    format!("S-1-5-80-{}-{}-{}-{}-{}", r(0), r(1), r(2), r(3), r(4))
}

/// Дескриптор службы с запретом записи/остановки для SYSTEM, TrustedInstaller, LocalService, NetworkService
/// и (для служб с собственным SID) самой службы. Остальные ACE исходного дескриптора сохраняются.
pub(crate) fn locked_service_sddl(original: &str, extra_sid: Option<&str>) -> String {
    const MASK: &str = "DCRPWPWDWO";
    const OUR_LOCK: &str = "(D;;DCRPWPWDWO;;;SY)";
    if original.contains(OUR_LOCK) {
        return original.to_string();
    }
    let mut deny = format!("(D;;{MASK};;;SY)(D;;{MASK};;;{TI_SID})(D;;{MASK};;;LS)(D;;{MASK};;;NS)");
    if let Some(sid) = extra_sid {
        deny.push_str(&format!("(D;;{MASK};;;{sid})"));
    }
    let Some(idx) = original.find("D:") else {
        return format!("D:{deny}(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)");
    };
    let prefix = &original[..idx];
    let after = &original[idx + 2..];
    let flags = ["NO_ACCESS_CONTROL", "PAI", "AI", "P"]
        .into_iter()
        .find(|f| after.starts_with(f))
        .unwrap_or("");
    let rest = &after[flags.len()..];
    format!("{prefix}D:{flags}{deny}{rest}")
}

pub(crate) fn default_service_sddl(name: &str) -> &'static str {
    match name {
        "wuauserv" | "UsoSvc" | "WaaSMedicSvc" => WU_LIKE,
        "BITS" => BITS_SDDL,
        "DoSvc" => DOSVC_SDDL,
        _ => DEFAULT_SERVICE_SDDL,
    }
}

impl Engine {
    fn hive_sub(path: &str) -> Res<(&'static str, String)> {
        let p = super::RegPath::parse(path)?;
        Ok((p.hive(), p.sub().to_string()))
    }

    /// Запускает TrustedInstaller (если нужно) и поднимает его службу.
    fn ensure_ti(&mut self) -> Res<()> {
        if crate::sys::service_running("TrustedInstaller") == Some(true) {
            return Ok(());
        }
        if self.service("TrustedInstaller").is_some_and(|c| c.start == 4) {
            let _ = self.exec("sc", &["config", "TrustedInstaller", "start=", "demand"]);
        }
        let _ = self.exec("sc", &["start", "TrustedInstaller"]);
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(8) {
            if crate::sys::service_running("TrustedInstaller") == Some(true) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("служба TrustedInstaller не запустилась".into())
    }

    /// Действие с правами TrustedInstaller. При неудаче — с правами администратора.
    pub(crate) fn under_ti<T>(&mut self, what: &str, f: impl FnOnce() -> Res<T>) -> Res<T> {
        if self.mode == Mode::Test {
            self.calls.push(format!("PRIV {what}"));
            return f();
        }
        self.assert_writable(what)?;
        if self.ensure_ti().is_err() {
            self.log(Level::Warn, "TrustedInstaller недоступен — действие выполняется от администратора");
            super::native::enable_process_privileges();
            return f();
        }
        match super::native::impersonate_trusted_installer() {
            Ok(guard) => {
                let result = f();
                drop(guard);
                result
            }
            Err(why) => {
                self.log(Level::Warn, format!("Имперсонация TrustedInstaller не удалась ({why}) — действие от администратора"));
                super::native::enable_process_privileges();
                f()
            }
        }
    }

    // ----- SDDL реестра -----

    pub fn reg_sddl(&mut self, path: &str) -> Option<String> {
        if self.mode == Mode::Test {
            return self.fakes.get(&format!("acl:{path}")).cloned();
        }
        let Ok((hive, sub)) = Self::hive_sub(path) else { return None };
        if hive != "HKLM" {
            return None;
        }
        super::native::get_key_sddl(&sub)
    }

    pub fn set_reg_sddl(&mut self, path: &str, sddl: &str) -> Res {
        self.assert_writable(&format!("права {path}"))?;
        if self.mode == Mode::Test {
            self.calls.push(format!("ACL {path}"));
            self.fakes.insert(format!("acl:{path}"), sddl.to_string());
            return Ok(());
        }
        let (hive, sub) = Self::hive_sub(path)?;
        if hive != "HKLM" {
            return Err("Права меняются только у разделов HKLM".into());
        }
        let sub = sub.to_string();
        let ok = self.under_ti(&format!("права {path}"), || Ok(super::native::set_key_sddl(&sub, sddl)))?;
        if ok {
            self.log(Level::Change, format!("ACL {path}"));
            Ok(())
        } else {
            Err(format!("Не удалось изменить права раздела {path}"))
        }
    }

    pub fn unlock_reg(&mut self, path: &str) -> Res {
        self.set_reg_sddl(path, RESTORE_ALLOW_SDDL)
    }

    pub fn add_reg_deny(&mut self, path: &str, extra_sid: Option<&str>) -> Res {
        self.set_reg_sddl(path, &deny_sddl(extra_sid))
    }

    pub fn remove_reg_deny(&mut self, path: &str) -> Res {
        self.unlock_reg(path)
    }

    /// Запрет записи для SYSTEM и TrustedInstaller.
    pub fn reg_denied(&mut self, path: &str) -> bool {
        self.reg_sddl(path).is_some_and(|s| sddl_has_deny(&s, "SY") && sddl_has_deny(&s, TI_SID))
    }

    /// Все существующие ControlSet-пути службы (`SYSTEM\ControlSet00N\Services\<имя>`).
    pub fn all_control_sets(&self, service: &str) -> Vec<String> {
        let mut paths: Vec<String> = self
            .subkeys(r"HKLM\SYSTEM")
            .into_iter()
            .filter(|k| k.starts_with("ControlSet") && k["ControlSet".len()..].chars().all(|c| c.is_ascii_digit()))
            .map(|k| format!(r"HKLM\SYSTEM\{k}\Services\{service}"))
            .filter(|p| self.key_exists(p))
            .collect();
        let current = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{service}");
        if self.key_exists(&current) && !paths.iter().any(|p| p.eq_ignore_ascii_case(&current)) {
            paths.push(current);
        }
        paths
    }

    // ----- SDDL служб -----

    pub fn service_sddl(&mut self, name: &str) -> Option<String> {
        if self.mode == Mode::Test
            && let Some(v) = self.fakes.get(&format!("sddl:{name}"))
        {
            return Some(v.clone());
        }
        if let Ok(out) = self.query("sc", &["sdshow", name])
            && out.ok()
        {
            for line in out.text.lines().rev() {
                let line = line.trim();
                if !line.is_empty() && (line.starts_with("D:") || line.starts_with("O:")) {
                    return Some(line.to_string());
                }
            }
        }
        // Запасной путь — бинарное значение Security в разделе службы.
        for path in [
            format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}\Security"),
            format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{name}"),
        ] {
            if let Some(RegData::Binary(b)) = self.reg(&path, "Security")
                && let Some(s) = super::native::sddl_from_bytes(&b)
            {
                return Some(s);
            }
        }
        None
    }

    pub fn set_service_sddl(&mut self, name: &str, sddl: &str) -> Res {
        self.assert_writable(&format!("права службы {name}"))?;
        if self.mode == Mode::Test {
            self.calls.push(format!("SERVICE ACL {name}"));
            self.fakes.insert(format!("sddl:{name}"), sddl.to_string());
            return Ok(());
        }
        let out = self.exec("sc", &["sdset", name, sddl])?;
        if out.ok() {
            self.fakes.insert(format!("sddl:{name}"), sddl.to_string());
            self.log(Level::Change, format!("SERVICE ACL {name}"));
            return Ok(());
        }
        let name_owned = name.to_string();
        let sddl_owned = sddl.to_string();
        let ok = self.under_ti(&format!("права службы {name}"), || {
            Ok(super::native::set_service_sddl(&name_owned, &sddl_owned))
        })?;
        if ok {
            self.fakes.insert(format!("sddl:{name}"), sddl.to_string());
            self.log(Level::Change, format!("SERVICE ACL {name}"));
            Ok(())
        } else {
            Err(format!("Не удалось изменить дескриптор службы {name}"))
        }
    }

    /// Пишет `Security` (бинарный self-relative SD) во все ControlSet службы.
    pub fn write_service_security(&mut self, name: &str, sddl: &str) -> Res {
        let reg_sddl = registry_service_sddl(sddl);
        let Some(bytes) = super::native::sddl_to_bytes(&reg_sddl) else {
            return Err(format!("Не удалось преобразовать SDDL службы {name}"));
        };
        let paths = self.all_control_sets(name);
        for path in paths {
            self.set_reg(&format!(r"{path}\Security"), "Security", RegData::Binary(bytes.clone()))?;
        }
        Ok(())
    }

    /// Убирает из записи твика копии `Security`, снятые уже с запретом для SYSTEM: возврат такой копии запер бы
    /// службу снова после перезагрузки.
    pub fn forget_locked_security(&mut self, id: &str, service: &str) -> Res {
        let key = format!(r"\services\{service}\security|security").to_lowercase();
        let locked = |b: &RegBackup| {
            let data = RegData::from_json(b.kind.as_deref().unwrap_or_default(), &b.value);
            matches!(data, Some(RegData::Binary(bytes)) if super::native::sddl_from_bytes(&bytes).is_some_and(|s| sddl_has_deny(&s, "SY")))
        };
        let paths: Vec<String> = self
            .record(id)
            .map(|r| r.registry.iter().filter(|b| b.id.ends_with(&key) && locked(b)).map(|b| b.path.clone()).collect())
            .unwrap_or_default();
        paths.iter().try_for_each(|path| self.forget_value(id, path, "Security"))
    }

    pub fn service_dacl_locked(&mut self, name: &str) -> bool {
        self.service_sddl(name).is_some_and(|s| sddl_has_deny(&s, "SY"))
    }

    // ----- Файлы и задачи -----

    pub fn enable_file_privileges(&self) {
        if self.made_live() {
            super::native::enable_process_privileges();
        }
    }

    fn made_live(&self) -> bool {
        self.mode == Mode::Live
    }

    fn try_command(&mut self, program: &str, args: &[&str], what: &str) {
        match self.exec(program, args) {
            Ok(out) if !out.ok() => self.log(Level::Info, format!("{what}: код {}", out.code)),
            Ok(_) => {}
            Err(e) => self.log(Level::Warn, format!("{what}: {e}")),
        }
    }

    /// Даёт администраторам полный доступ и снимает запреты SYSTEM/TI (takeown + icacls).
    pub fn grant_admin_path(&mut self, path: &Path, tree: bool) -> Res {
        let shown = path.display().to_string();
        self.assert_writable(&shown)?;
        if self.mode == Mode::Test {
            self.calls.push(format!("GRANT {shown}"));
            return Ok(());
        }
        self.enable_file_privileges();
        let s = shown.as_str();
        if tree {
            self.try_command("takeown", &["/F", s, "/R", "/D", "Y", "/A"], "takeown");
            self.try_command("icacls", &[s, "/grant", "*S-1-5-32-544:(OI)(CI)(F)", "/T"], "icacls grant");
            self.try_command("icacls", &[s, "/remove:d", "*S-1-5-18", "/T"], "icacls un-deny SYSTEM");
            self.try_command("icacls", &[s, "/remove:d", r"NT SERVICE\TrustedInstaller", "/T"], "icacls un-deny TI");
        } else {
            self.try_command("takeown", &["/F", s, "/A"], "takeown");
            self.try_command("icacls", &[s, "/grant", "*S-1-5-32-544:(F)"], "icacls grant");
            self.try_command("icacls", &[s, "/remove:d", "*S-1-5-18"], "icacls un-deny SYSTEM");
            self.try_command("icacls", &[s, "/remove:d", r"NT SERVICE\TrustedInstaller"], "icacls un-deny TI");
        }
        Ok(())
    }

    /// Запрет записи/удаления файла для SYSTEM и TrustedInstaller.
    pub fn deny_file(&mut self, path: &Path, rights: &str, recursive: bool) -> Res {
        let shown = path.display().to_string();
        self.assert_writable(&shown)?;
        if self.mode == Mode::Test {
            self.calls.push(format!("DENY FILE {shown}"));
            return Ok(());
        }
        self.enable_file_privileges();
        let mut tail: Vec<&str> = vec![];
        if recursive {
            tail.push("/T");
        }
        for sid in ["*S-1-5-18", r"NT SERVICE\TrustedInstaller"] {
            let rule = format!("{sid}:{rights}");
            let mut args = vec![shown.as_str(), "/deny", rule.as_str()];
            args.extend(tail.iter().copied());
            self.try_command("icacls", &args, "icacls deny");
        }
        Ok(())
    }

    pub fn remove_file_deny(&mut self, path: &Path, recursive: bool) -> Res {
        let shown = path.display().to_string();
        self.assert_writable(&shown)?;
        if self.mode == Mode::Test {
            self.calls.push(format!("UNDENY FILE {shown}"));
            return Ok(());
        }
        self.enable_file_privileges();
        for sid in ["*S-1-5-18", r"NT SERVICE\TrustedInstaller"] {
            let mut args = vec![shown.as_str(), "/remove:d", sid];
            if recursive {
                args.push("/T");
            }
            self.try_command("icacls", &args, "icacls remove deny");
        }
        Ok(())
    }

    /// Переименование файла после снятия защиты (smartscreen.exe, UPFC, WaaSMedic).
    pub fn rename_file(&mut self, from: &Path, to: &Path) -> Res {
        let shown = format!("{} -> {}", from.display(), to.display());
        self.assert_writable(&shown)?;
        if self.mode == Mode::Test {
            self.calls.push(format!("RENAME {shown}"));
            return Ok(());
        }
        if to.exists()
            && let Err(e) = std::fs::remove_file(to)
        {
            return Err(format!("Не удалось удалить {}: {e}", to.display()));
        }
        let mut result = std::fs::rename(from, to);
        if result.is_err() {
            self.grant_admin_path(from, false)?;
            result = std::fs::rename(from, to);
        }
        result.map_err(|e| format!("Не удалось переименовать {shown}: {e}"))?;
        self.log(Level::Change, format!("RENAME {shown}"));
        Ok(())
    }

    /// Включает или выключает задачу правкой XML в `System32\Tasks` (работает без службы Schedule).
    pub fn set_task_file_enabled(&mut self, task: &str, enabled: bool) -> Res<bool> {
        if self.mode == Mode::Test {
            self.calls.push(format!("TASKFILE {task} {}", if enabled { "enable" } else { "disable" }));
            return Ok(true);
        }
        self.assert_writable(&format!("файл задачи {task}"))?;
        let path = system_root().join("System32").join("Tasks").join(task.trim_start_matches('\\'));
        if !path.is_file() {
            return Ok(false);
        }
        self.enable_file_privileges();
        let _ = self.grant_admin_path(&path, false);
        let bytes = std::fs::read(&path).map_err(|e| format!("Не удалось прочитать {}: {e}", path.display()))?;
        let (text, encoding) = decode_task_xml(&bytes);
        let Some(updated) = set_task_enabled_in_xml(&text, enabled) else {
            return Ok(false);
        };
        let out = encode_task_xml(&updated, encoding);
        std::fs::write(&path, out).map_err(|e| format!("Не удалось записать {}: {e}", path.display()))?;
        self.log(Level::Change, format!("TASKFILE {task} {}", if enabled { "enable" } else { "disable" }));
        Ok(true)
    }

}

pub(crate) fn decode_task_xml(bytes: &[u8]) -> (String, u8) {
    // 1 — UTF-16 LE с BOM, 2 — UTF-16 BE, 3 — UTF-8 с BOM, 0 — UTF-8.
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        (String::from_utf16_lossy(&units), 1)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        (String::from_utf16_lossy(&units), 2)
    } else if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        (String::from_utf8_lossy(&bytes[3..]).into_owned(), 3)
    } else {
        (String::from_utf8_lossy(bytes).into_owned(), 0)
    }
}

pub(crate) fn encode_task_xml(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        1 => {
            let mut out = vec![0xFF, 0xFE];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        2 => {
            let mut out = vec![0xFE, 0xFF];
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        3 => {
            let mut out = vec![0xEF, 0xBB, 0xBF];
            out.extend_from_slice(text.as_bytes());
            out
        }
        _ => text.as_bytes().to_vec(),
    }
}

fn set_task_enabled_in_xml(xml: &str, enabled: bool) -> Option<String> {
    let start = xml.find("<Settings")?;
    let end = xml[start..].find("</Settings>")? + start + "</Settings>".len();
    let val = if enabled { "true" } else { "false" };
    let section = &xml[start..end];
    let (new_section, changed) = if let Some(open) = section.find("<Enabled") {
        // Ищем конец открывающего тега и закрывающий </Enabled>.
        let tag_end = section[open..].find('>')? + open;
        if let Some(close) = section.find("</Enabled>")
            && close > tag_end
        {
            let inner = &section[tag_end + 1..close];
            if inner == val {
                return Some(xml.to_string());
            }
            let mut s = String::with_capacity(section.len());
            s.push_str(&section[..tag_end + 1]);
            s.push_str(val);
            s.push_str(&section[close..]);
            (s, true)
        } else {
            // Пустой элемент <Enabled/>: заменяем на <Enabled>val</Enabled>.
            let mut s = String::new();
            s.push_str(&section[..open]);
            s.push_str(&format!("<Enabled>{val}</Enabled>"));
            s.push_str(&section[tag_end + 1..]);
            (s, true)
        }
    } else {
        let insert = end - "</Settings>".len();
        let mut s = String::new();
        s.push_str(&xml[..start]);
        s.push_str(&xml[start..insert]);
        s.push_str(&format!("<Enabled>{val}</Enabled>"));
        s.push_str(&xml[insert..]);
        return Some(s);
    };
    let _ = changed;
    let mut out = String::with_capacity(xml.len() + val.len());
    out.push_str(&xml[..start]);
    out.push_str(&new_section);
    out.push_str(&xml[end..]);
    Some(out)
}


#[cfg(test)]
mod sid_tests {
    use super::*;

    #[test]
    fn service_sids_match_windows() {
        assert_eq!(service_sid("wuauserv"), "S-1-5-80-1014140700-3308905587-3330345912-272242898-93311788");
        assert_eq!(service_sid("BITS"), "S-1-5-80-864916184-135290571-3087830041-1716922880-4237303741");
        assert_eq!(service_sid("WaaSMedicSvc"), "S-1-5-80-2169053098-454685327-3448947123-3791923320-414336915");
        assert_eq!(service_sid("DoSvc"), "S-1-5-80-3055155277-3816794035-3994065555-2874236192-2193176987");
    }

    #[test]
    fn locked_service_sddl_keeps_original_aces_and_adds_denies() {
        let original = "D:(A;;CCLCSWRPLORC;;;AU)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)";
        let locked = locked_service_sddl(original, Some("S-1-5-80-1"));
        assert!(locked.starts_with("D:(D;;DCRPWPWDWO;;;SY)(D;;DCRPWPWDWO;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)"));
        assert!(locked.contains("(D;;DCRPWPWDWO;;;S-1-5-80-1)"));
        assert!(locked.ends_with("(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)"));
        assert_eq!(locked_service_sddl(&locked, None), locked);
        assert!(locked_service_sddl("O:SYD:PAI(A;;KA;;;BA)", None).starts_with("O:SYD:PAI(D;;"));
    }
}
