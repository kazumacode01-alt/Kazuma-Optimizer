//! Локальная групповая политика компьютера: файл `Registry.pol` (формат PReg), `gpt.ini` и `gpupdate`.
//! Значения политик, которые охраняет драйвер Windows UCPD, программа записать не может, а служба групповой
//! политики — может. Запись из файла политики служба убирает сама, когда её в файле больше нет.

use super::registry::RegPath;
use super::{Engine, Level, Mode, Res};
use crate::engine::RegData;
use std::path::{Path, PathBuf};

const HEADER: &[u8] = b"PReg\x01\x00\x00\x00";
const REG_DWORD: u32 = 4;
/// Расширение «Реестр» и оснастка «Административные шаблоны»: без них в `gpt.ini` служба файл не читает.
const REGISTRY_CSE: &str = "[{35378EAC-683F-11D2-A89A-00C04FBBCFA2}{D02B1F72-3407-48AE-BA88-E8213C6761F1}]";

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PolEntry {
    pub key: String,
    pub name: String,
    pub kind: u32,
    pub data: Vec<u8>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let b = self.bytes.get(self.at..self.at + n)?.to_vec();
        self.at += n;
        Some(b)
    }

    fn unit(&mut self) -> Option<u16> {
        let b = self.bytes(2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }

    fn expect(&mut self, c: char) -> Option<()> {
        (self.unit()? == c as u16).then_some(())
    }

    fn text(&mut self) -> Option<String> {
        let mut units = vec![];
        loop {
            match self.unit()? {
                0 => break,
                c => units.push(c),
            }
        }
        String::from_utf16(&units).ok()
    }

    fn dword(&mut self) -> Option<u32> {
        let b = self.bytes(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Записи файла политики. Пустой файл — политики нет; чужой формат — `None`.
pub(super) fn parse(bytes: &[u8]) -> Option<Vec<PolEntry>> {
    if bytes.is_empty() {
        return Some(vec![]);
    }
    let mut r = Reader { bytes: bytes.strip_prefix(HEADER)?, at: 0 };
    let mut out = vec![];
    while r.at < r.bytes.len() {
        r.expect('[')?;
        let key = r.text()?;
        r.expect(';')?;
        let name = r.text()?;
        r.expect(';')?;
        let kind = r.dword()?;
        r.expect(';')?;
        let size = r.dword()? as usize;
        r.expect(';')?;
        let data = r.bytes(size)?;
        r.expect(']')?;
        out.push(PolEntry { key, name, kind, data });
    }
    Some(out)
}

pub(super) fn build(entries: &[PolEntry]) -> Vec<u8> {
    let text = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let mark = |c: char| (c as u16).to_le_bytes();
    let mut out = HEADER.to_vec();
    for x in entries {
        out.extend(mark('['));
        out.extend(text(&x.key));
        out.extend(mark(';'));
        out.extend(text(&x.name));
        out.extend(mark(';'));
        out.extend(x.kind.to_le_bytes());
        out.extend(mark(';'));
        out.extend((x.data.len() as u32).to_le_bytes());
        out.extend(mark(';'));
        out.extend(&x.data);
        out.extend(mark(']'));
    }
    out
}

/// Ставит DWORD вместо прежней записи этого значения и вместо команды его удалить (`**del.`).
pub(super) fn set_dword(entries: &mut Vec<PolEntry>, key: &str, name: &str, value: u32) {
    let deleted = format!("**del.{name}");
    entries.retain(|x| !(x.key.eq_ignore_ascii_case(key) && (x.name.eq_ignore_ascii_case(name) || x.name.eq_ignore_ascii_case(&deleted))));
    entries.push(PolEntry { key: key.into(), name: name.into(), kind: REG_DWORD, data: value.to_le_bytes().to_vec() });
}

/// `gpt.ini` с расширением «Реестр» и следующей версией политики компьютера (младшие 16 бит `Version`).
/// Версия только растёт: по ней служба узнаёт, что политика изменилась.
pub(super) fn next_gpt(old: &str) -> String {
    let mut lines: Vec<String> = old.lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect();
    if !lines.iter().any(|l| l.trim().eq_ignore_ascii_case("[General]")) {
        lines.insert(0, "[General]".into());
    }
    let field = |lines: &[String], name: &str| lines.iter().position(|l| l.split('=').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(name)));
    let value = |l: &str| l.split_once('=').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let names = field(&lines, "gPCMachineExtensionNames");
    let listed = names.map(|i| value(&lines[i])).unwrap_or_default();
    if !listed.to_ascii_uppercase().contains(&REGISTRY_CSE[..39]) {
        // Группы «[{расширение}{оснастка}…]» идут по возрастанию GUID расширения
        let mut groups: Vec<String> = listed.trim_matches(['[', ']']).split("][").filter(|g| !g.is_empty()).map(str::to_string).collect();
        groups.push(REGISTRY_CSE.trim_matches(['[', ']']).into());
        groups.sort_by_key(|g| g.to_ascii_uppercase());
        let line = format!("gPCMachineExtensionNames=[{}]", groups.join("]["));
        match names {
            Some(i) => lines[i] = line,
            None => lines.push(line),
        }
    }
    let version = field(&lines, "Version").map(|i| value(&lines[i]).parse::<u32>().unwrap_or(0)).unwrap_or(0);
    let next = (version & 0xFFFF_0000) | ((version & 0xFFFF) + 1).min(0xFFFF);
    match field(&lines, "Version") {
        Some(i) => lines[i] = format!("Version={next}"),
        None => lines.push(format!("Version={next}")),
    }
    lines.join("\r\n") + "\r\n"
}

impl Engine {
    fn policy_dir(&self) -> PathBuf {
        match self.mode {
            Mode::Test => self.data_dir.join("GroupPolicy"),
            _ => super::process::system_root().join(r"System32\GroupPolicy"),
        }
    }

    pub(super) fn policy_file(&self) -> PathBuf {
        self.policy_dir().join(r"Machine\Registry.pol")
    }

    /// В песочнице файлы политики пишутся по-настоящему: по ним работает изображение службы.
    fn put_policy_file(&mut self, file: &Path, bytes: &[u8]) -> Res {
        if self.mode == Mode::Test {
            let made = file.parent().map_or(Ok(()), std::fs::create_dir_all);
            return made.and_then(|()| std::fs::write(file, bytes)).map_err(|e| e.to_string());
        }
        if let Some(dir) = file.parent() {
            self.create_dir(dir)?;
        }
        self.write_file_bytes(file, bytes)
    }

    /// Значение политики компьютера через локальную групповую политику: запись в `Registry.pol` с копией файла,
    /// затем `gpupdate`. Откат возвращает файл, и служба убирает значение сама.
    pub(super) fn set_group_policy(&mut self, p: &RegPath, name: &str, value: u32) -> Res {
        let file = self.policy_file();
        let shown = file.display().to_string();
        let existed = file.exists();
        let current = std::fs::read(&file).unwrap_or_default();
        let mut entries = parse(&current).ok_or_else(|| format!("{shown}: формат файла не распознан"))?;
        if !existed {
            // Файл без записей равен отсутствию политики: его копия и вернётся при откате
            self.put_policy_file(&file, HEADER)?;
        }
        let saved = self.ctx.as_ref().is_some_and(|c| c.files.iter().any(|f| f.path == shown));
        self.backup_file(&file, true)?;
        set_dword(&mut entries, p.sub(), name, value);
        self.put_policy_file(&file, &build(&entries))?;
        let path = p.to_string();
        let applied = self.refresh_group_policy().and_then(|()| {
            (self.reg(&path, name) == Some(RegData::Dword(value))).then_some(()).ok_or_else(|| "групповая политика его не применила".to_string())
        });
        if let Err(why) = applied {
            // Политика не действует (в Windows «Домашняя» служба файл не читает): файл возвращается сразу
            if existed { self.put_policy_file(&file, &current)? } else { self.remove_path(&file)? }
            if !saved && let Some(c) = &mut self.ctx {
                c.files.retain(|f| f.path != shown);
            }
            return Err(format!(r"{p}\{name}: значение охраняет драйвер Windows UCPD, {why}"));
        }
        self.log(Level::Change, format!(r"GPO  {p}\{name} = {value}"));
        Ok(())
    }

    /// Новая версия политики в `gpt.ini` и `gpupdate`. В песочнице службу изображает сама программа.
    pub(super) fn refresh_group_policy(&mut self) -> Res {
        let gpt = self.policy_dir().join("gpt.ini");
        let old = std::fs::read_to_string(&gpt).unwrap_or_default();
        self.put_policy_file(&gpt, next_gpt(&old).as_bytes())?;
        self.exec_ok("gpupdate", &["/target:computer", "/force"])?;
        if self.mode == Mode::Test {
            let entries = parse(&std::fs::read(self.policy_file()).unwrap_or_default()).unwrap_or_default();
            for x in entries.iter().filter(|x| x.kind == REG_DWORD && x.data.len() == 4 && !x.name.starts_with("**")) {
                let value = RegData::Dword(u32::from_le_bytes([x.data[0], x.data[1], x.data[2], x.data[3]]));
                self.write_raw(&RegPath::parse(&format!(r"HKLM\{}", x.key))?, &x.name, &value).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_file_round_trip() {
        // Файл с ноутбука владельца: раздел без значений и одна политика DWORD
        let mut entries = vec![
            PolEntry { key: r"Software\Policies\Microsoft\Windows\QoS".into(), name: String::new(), kind: 0, data: vec![] },
            PolEntry { key: r"Software\Policies\Microsoft\Windows\WindowsUpdate".into(), name: "ExcludeWUDriversInQualityUpdate".into(), kind: 4, data: vec![1, 0, 0, 0] },
            PolEntry { key: r"Software\Policies\Microsoft\Dsh".into(), name: "**del.AllowNewsAndInterests".into(), kind: 1, data: vec![32, 0, 0, 0] },
        ];
        let bytes = build(&entries);
        assert!(bytes.starts_with(b"PReg\x01\x00\x00\x00"));
        assert_eq!(parse(&bytes), Some(entries.clone()));
        set_dword(&mut entries, r"software\policies\microsoft\dsh", "AllowNewsAndInterests", 0);
        assert_eq!(entries.len(), 3, "команда удаления значения заменена");
        assert_eq!(entries[2].data, vec![0, 0, 0, 0]);
        assert_eq!(parse(b"PReg\x01\x00\x00\x00[\x00"), None);
        assert_eq!(parse(b"garbage"), None);
        assert_eq!(parse(b""), Some(vec![]));
    }

    #[test]
    fn gpt_gets_the_registry_extension_and_a_new_version() {
        let fresh = next_gpt("");
        assert_eq!(fresh, format!("[General]\r\ngPCMachineExtensionNames={REGISTRY_CSE}\r\nVersion=1\r\n"));
        // Версия пользователя (старшие 16 бит) не меняется, расширения не повторяются
        let laptop = "[General]\r\ngPCMachineExtensionNames=[{35378EAC-683F-11D2-A89A-00C04FBBCFA2}{8FC0B734-A0E1-11D1-A7D3-0000F87571E3}{D02B1F72-3407-48AE-BA88-E8213C6761F1}]\r\nVersion=65573\r\n";
        let next = next_gpt(laptop);
        assert!(next.contains("Version=65574"), "{next}");
        assert_eq!(next.matches("35378EAC").count(), 1);
        let other = next_gpt("[General]\ngPCMachineExtensionNames=[{0ACDD40C-75AC-47AB-BAA0-BF6DE7E7FE63}{2DA6AA7F-8C88-471A-8D78-8C7A39BFB5B3}][{827D319E-6EAC-11D2-A4EA-00C04F79F83A}{803E14A0-B4FB-11D0-A0D0-00A0C90F574B}]\nVersion=3");
        let sorted = format!("=[{{0ACDD40C-75AC-47AB-BAA0-BF6DE7E7FE63}}{{2DA6AA7F-8C88-471A-8D78-8C7A39BFB5B3}}]{REGISTRY_CSE}[{{827D319E");
        assert!(other.contains(&sorted) && other.contains("Version=4"), "{other}");
    }
}
