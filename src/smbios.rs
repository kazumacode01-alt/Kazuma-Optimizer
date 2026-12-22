//! Сведения о памяти, корпусе и BIOS прямо из таблиц SMBIOS: быстро и без WMI.

use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RamModule {
    pub megabytes: u64,
    /// Заявленная и рабочая скорость, МТ/с.
    pub speed: u32,
    pub configured: u32,
    /// Тип по SMBIOS: 24 — DDR3, 26 — DDR4, 34 — DDR5.
    pub kind: u8,
    /// Ноутбучная планка (SO-DIMM).
    pub sodimm: bool,
    pub slot: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Smbios {
    pub ram: Vec<RamModule>,
    pub portable: bool,
    /// Дата BIOS в виде ГГГГ-ММ-ДД.
    pub bios_date: Option<String>,
}

/// Типы корпусов ноутбуков, планшетов и трансформеров.
const PORTABLE: [u8; 11] = [8, 9, 10, 11, 12, 14, 18, 21, 30, 31, 32];

struct Entry<'a> {
    body: &'a [u8],
    strings: Vec<String>,
}

impl Entry<'_> {
    fn byte(&self, at: usize) -> u8 {
        self.body.get(at).copied().unwrap_or(0)
    }

    fn word(&self, at: usize) -> u32 {
        u32::from(u16::from_le_bytes([self.byte(at), self.byte(at + 1)]))
    }

    fn string(&self, at: usize) -> &str {
        (self.byte(at) as usize).checked_sub(1).and_then(|i| self.strings.get(i)).map_or("", |s| s.trim())
    }
}

fn entries(table: &[u8]) -> Vec<Entry<'_>> {
    let mut out = vec![];
    let mut rest = table;
    while rest.len() >= 4 && usize::from(rest[1]) >= 4 && rest.len() >= usize::from(rest[1]) {
        let (body, tail) = rest.split_at(rest[1].into());
        // Строки идут после тела; список закрывается двумя нулями
        let Some(end) = tail.windows(2).position(|w| w == [0, 0]) else { break };
        let strings = tail[..end].split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
        let last = body[0] == 127;
        out.push(Entry { body, strings });
        if last {
            break;
        }
        rest = &tail[end + 2..];
    }
    out
}

fn ram_module(e: &Entry) -> Option<RamModule> {
    let megabytes = match e.word(0x0C) {
        0 | 0xFFFF => return None,
        0x7FFF => u64::from(e.word(0x1C)) | u64::from(e.word(0x1E) & 0x7FFF) << 16,
        kb if kb & 0x8000 != 0 => u64::from(kb & 0x7FFF) / 1024,
        mb => mb.into(),
    };
    let speed = e.word(0x15);
    let configured = e.word(0x20);
    Some(RamModule {
        megabytes,
        speed,
        configured: if configured == 0 { speed } else { configured },
        kind: e.byte(0x12),
        sodimm: e.byte(0x0E) == 13,
        slot: format!("{} {}", e.string(0x11), e.string(0x10)).trim().into(),
    })
}

/// «MM/DD/YYYY» → «YYYY-MM-DD».
fn iso_date(s: &str) -> Option<String> {
    let mut p = s.split('/');
    let (m, d, y) = (p.next()?, p.next()?, p.next()?);
    (m.len() == 2 && d.len() == 2 && y.len() == 4 && s.bytes().all(|b| b.is_ascii_digit() || b == b'/')).then(|| format!("{y}-{m}-{d}"))
}

fn parse(table: &[u8]) -> Smbios {
    let mut out = Smbios::default();
    for e in entries(table) {
        match e.body[0] {
            0 => out.bios_date = iso_date(e.string(0x08)),
            3 => out.portable |= PORTABLE.contains(&(e.byte(0x05) & 0x7F)),
            17 => out.ram.extend(ram_module(&e)),
            _ => {}
        }
    }
    out
}

pub fn read() -> Smbios {
    // SAFETY: первый вызов узнаёт размер, второй пишет не больше размера буфера.
    let raw = unsafe {
        let size = GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0);
        let mut buf = vec![0u8; size as usize];
        let n = GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), size);
        buf.truncate(n.min(size) as usize);
        buf
    };
    // Первые 8 байт — заголовок Windows: версия и длина таблицы
    raw.get(8..).map(parse).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: u8, len: u8, fields: &[(usize, &[u8])], strings: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; len.into()];
        (b[0], b[1]) = (kind, len);
        for (at, data) in fields {
            b[*at..at + data.len()].copy_from_slice(data);
        }
        for s in strings {
            b.extend(s.as_bytes());
            b.push(0);
        }
        b.extend(if strings.is_empty() { &[0u8, 0][..] } else { &[0u8][..] });
        b
    }

    #[test]
    fn parses_bios_chassis_and_memory() {
        let mut t = entry(0, 0x18, &[(8, &[2])], &["Vendor", "07/21/2021"]);
        t.extend(entry(3, 0x15, &[(5, &[0x8A])], &[]));
        t.extend(entry(17, 0x28, &[(0x0C, &[0x00, 0x20]), (0x0E, &[13, 0, 1, 2, 26]), (0x15, &[0x80, 0x0C]), (0x20, &[0x80, 0x0C])], &["DIMM 0", "P0 CHANNEL A"]));
        t.extend(entry(17, 0x28, &[], &[]));
        t.extend(entry(17, 0x28, &[(0x0C, &[0xFF, 0x7F]), (0x1C, &[0x00, 0x80, 0, 0])], &[]));
        t.extend(entry(127, 4, &[], &[]));
        let s = parse(&t);
        assert!(s.portable);
        assert_eq!(s.bios_date.as_deref(), Some("2021-07-21"));
        assert_eq!(s.ram.len(), 2, "пустой слот не считается");
        assert_eq!(s.ram[0], RamModule { megabytes: 8192, speed: 3200, configured: 3200, kind: 26, sodimm: true, slot: "P0 CHANNEL A DIMM 0".into() });
        assert_eq!(s.ram[1].megabytes, 32768);
    }

    #[test]
    fn damaged_table_does_not_panic() {
        for t in [&[][..], &[17, 40], &[17, 4, 0, 0], &[17, 2, 0, 0, 0, 0], &[0, 5, 0, 0, 9, 0, 0]] {
            parse(t);
        }
    }
}
