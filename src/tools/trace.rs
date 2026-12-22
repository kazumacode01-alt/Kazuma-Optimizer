//! Время DPC и ISR каждого драйвера: события ядра Windows (ETW). Нужны права администратора. Систему не меняет:
//! сеанс событий живёт только во время замера.

use crate::engine::{Res, enable_process_privileges};
use std::collections::HashMap;
use std::time::Duration;
use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_FLAG_DPC, EVENT_TRACE_FLAG_INTERRUPT, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_RAW_TIMESTAMP,
    PROCESS_TRACE_MODE_REAL_TIME, PerfInfoGuid, ProcessTrace, StartTraceW, WNODE_FLAG_TRACED_GUID,
};
use windows_sys::Win32::System::Performance::QueryPerformanceFrequency;
use windows_sys::core::GUID;

const SESSION: &str = "KazumaOptimizer-DPC";
const SESSION_ID: GUID = GUID::from_u128(0x6f1c5a52_0f6b_4c0e_9d0b_6b1f0a4c7e21);

/// Драйвер и его работа за время замера. Время — в микросекундах.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Driver {
    /// «nvlddmkm.sys».
    pub file: String,
    /// Название из свойств файла: «NVIDIA Windows Kernel Mode Driver».
    pub title: String,
    pub dpc: Work,
    pub isr: Work,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    pub count: u64,
    pub total: f64,
    pub longest: f64,
}

impl Work {
    fn add(&mut self, micros: f64) {
        self.count += 1;
        self.total += micros;
        self.longest = self.longest.max(micros);
    }
}

/// Модуль ядра: где лежит в памяти и на диске.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Module {
    base: u64,
    size: u64,
    path: String,
}

#[derive(Default)]
struct Sums {
    dpc: HashMap<u64, Work>,
    isr: HashMap<u64, Work>,
    /// Тактов счётчика в микросекунде.
    ticks: f64,
}

/// Номера событий PerfInfo: DPC, DPC таймера, DPC в потоке и прерывание.
const ISR: [u8; 2] = [67, 50];
const DPC: [u8; 3] = [66, 68, 69];

impl Sums {
    /// Начало данных события: время начала и адрес процедуры. Время самого события — её конец.
    fn event(&mut self, opcode: u8, end: i64, data: &[u8]) {
        let number = |at: usize| data.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
        let (Some(start), Some(routine)) = (number(0), number(8)) else { return };
        let micros = (end - start as i64) as f64 / self.ticks;
        // Событие с чужими часами или потерянным началом
        if !(0.0..1e6).contains(&micros) {
            return;
        }
        if ISR.contains(&opcode) {
            self.isr.entry(routine).or_default().add(micros);
        } else if DPC.contains(&opcode) {
            self.dpc.entry(routine).or_default().add(micros);
        }
    }

    /// Складывает процедуры по драйверам: сверху те, кто занимал процессор дольше.
    fn drivers(&self, modules: &[Module]) -> Vec<Driver> {
        let mut out: HashMap<String, Driver> = HashMap::new();
        for (is_dpc, list) in [(true, &self.dpc), (false, &self.isr)] {
            for (routine, w) in list {
                let module = modules.iter().find(|m| (m.base..m.base + m.size).contains(routine));
                let path = module.map_or_else(String::new, |m| m.path.clone());
                let file = path.rsplit('\\').next().filter(|f| !f.is_empty()).unwrap_or("неизвестный драйвер").to_string();
                let d = out.entry(file.to_lowercase()).or_insert_with(|| Driver { title: title(&path), file, ..Driver::default() });
                let sum = if is_dpc { &mut d.dpc } else { &mut d.isr };
                sum.count += w.count;
                sum.total += w.total;
                sum.longest = sum.longest.max(w.longest);
            }
        }
        let mut out: Vec<Driver> = out.into_values().collect();
        out.sort_by(|a, b| (b.dpc.total + b.isr.total).total_cmp(&(a.dpc.total + a.isr.total)).then_with(|| a.file.cmp(&b.file)));
        out
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Путь ядра («\SystemRoot\System32\drivers\x.sys», «\??\C:\…») → обычный.
fn disk_path(kernel: &str) -> String {
    let root = crate::engine::system_root().display().to_string();
    match kernel.to_lowercase() {
        l if l.starts_with(r"\systemroot\") => format!(r"{root}\{}", &kernel[12..]),
        l if l.starts_with(r"\windows\") => format!(r"{root}\{}", &kernel[9..]),
        l if l.starts_with(r"\??\") => kernel[4..].to_string(),
        _ => kernel.to_string(),
    }
}

/// Название драйвера из свойств файла.
fn title(kernel: &str) -> String {
    if kernel.is_empty() {
        return String::new();
    }
    let path = wide(&disk_path(kernel));
    // SAFETY: буфер выделен по размеру от Windows; VerQueryValueW возвращает указатели внутрь этого буфера и их длину.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return String::new();
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return String::new();
        }
        let query = |block: &str| {
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            let block = wide(block);
            (VerQueryValueW(data.as_ptr().cast(), block.as_ptr(), &mut p, &mut len) != 0 && !p.is_null() && len > 0).then_some((p.cast::<u16>(), len as usize))
        };
        let Some((lang, _)) = query(r"\VarFileInfo\Translation") else { return String::new() };
        let block = format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", *lang, *lang.add(1));
        let Some((text, len)) = query(&block) else { return String::new() };
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len)).trim_end_matches('\0').trim().to_string()
    }
}

/// Загруженные модули ядра. Без привилегии отладки Windows отдаёт нулевые адреса.
fn modules() -> Vec<Module> {
    const SYSTEM_MODULE_INFORMATION: i32 = 11;
    /// Одна запись RTL_PROCESS_MODULE_INFORMATION: 296 байт в 64-разрядной Windows.
    const ENTRY: usize = 296;
    enable_process_privileges();
    let mut need = 0u32;
    // SAFETY: первый вызов узнаёт размер, второй заполняет буфер; ядро пишет не больше переданного размера.
    let buf = unsafe {
        NtQuerySystemInformation(SYSTEM_MODULE_INFORMATION, std::ptr::null_mut(), 0, &mut need);
        let mut buf = vec![0u8; need as usize + 64 * ENTRY];
        if NtQuerySystemInformation(SYSTEM_MODULE_INFORMATION, buf.as_mut_ptr().cast(), buf.len() as u32, &mut need) < 0 {
            return vec![];
        }
        buf
    };
    parse_modules(&buf, ENTRY)
}

/// Список модулей: число записей, затем записи с выравниванием по 8 байтам.
fn parse_modules(buf: &[u8], entry: usize) -> Vec<Module> {
    let count = buf.get(..4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let list = buf.get(8..).unwrap_or_default().chunks_exact(entry).take(count);
    list.filter_map(|m| {
        let base = u64::from_le_bytes(m[16..24].try_into().unwrap());
        let size = u32::from_le_bytes(m[24..28].try_into().unwrap());
        let path = &m[40..];
        let path = String::from_utf8_lossy(&path[..path.iter().position(|b| *b == 0).unwrap_or(path.len())]).into_owned();
        (base != 0).then_some(Module { base, size: size.into(), path })
    })
    .collect()
}

/// Параметры сеанса: после структуры лежит место под его имя.
#[repr(C)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn properties() -> Properties {
    // SAFETY: структура состоит из чисел и пустых указателей, нули для неё допустимы.
    let mut p: Properties = unsafe { std::mem::zeroed() };
    p.head.Wnode.BufferSize = size_of::<Properties>() as u32;
    p.head.Wnode.Guid = SESSION_ID;
    p.head.Wnode.ClientContext = 1; // часы QueryPerformanceCounter
    p.head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.head.BufferSize = 256;
    p.head.MinimumBuffers = 32;
    p.head.MaximumBuffers = 128;
    p.head.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE;
    p.head.FlushTimer = 1;
    p.head.EnableFlags = EVENT_TRACE_FLAG_DPC | EVENT_TRACE_FLAG_INTERRUPT;
    p.head.LoggerNameOffset = std::mem::offset_of!(Properties, name) as u32;
    p
}

fn stop(handle: CONTROLTRACE_HANDLE) {
    let (mut p, name) = (properties(), wide(SESSION));
    // SAFETY: имя завершается нулём, размер структуры указан внутри неё.
    unsafe {
        ControlTraceW(handle, name.as_ptr(), &mut p.head, EVENT_TRACE_CONTROL_STOP);
    }
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: запись действительна во время вызова; Context — указатель на Sums, который живёт до конца ProcessTrace.
    unsafe {
        let r = &*record;
        let id = &r.EventHeader.ProviderId;
        if (id.data1, id.data2, id.data3, id.data4) != (PerfInfoGuid.data1, PerfInfoGuid.data2, PerfInfoGuid.data3, PerfInfoGuid.data4) || r.UserData.is_null() {
            return;
        }
        let data = std::slice::from_raw_parts(r.UserData.cast::<u8>(), r.UserDataLength.into());
        (*r.UserContext.cast::<Sums>()).event(r.EventHeader.EventDescriptor.Opcode, r.EventHeader.TimeStamp, data);
    }
}

/// Собирает события `seconds` секунд и раскладывает их по драйверам.
pub fn measure(seconds: u64) -> Res<Vec<Driver>> {
    let mut frequency = 0i64;
    // SAFETY: функция записывает одно число.
    unsafe { QueryPerformanceFrequency(&mut frequency) };
    let mut sums = Sums { ticks: frequency as f64 / 1e6, ..Sums::default() };
    let mut name = wide(SESSION);
    // Сеанс прерванного замера остаётся в системе до перезагрузки
    stop(CONTROLTRACE_HANDLE { Value: 0 });
    let (mut handle, mut p) = (CONTROLTRACE_HANDLE { Value: 0 }, properties());
    // SAFETY: имя завершается нулём, размер структуры указан внутри неё.
    match unsafe { StartTraceW(&mut handle, name.as_ptr(), &mut p.head) } {
        ERROR_SUCCESS => {}
        ERROR_ACCESS_DENIED => return Err("Работу отдельных драйверов Windows показывает только администратору".into()),
        ERROR_ALREADY_EXISTS => return Err("Прошлый замер драйверов ещё не закончился".into()),
        code => return Err(format!("Windows не начала запись событий ядра (код {code})")),
    }
    // SAFETY: структура из чисел и пустых указателей; имя и sums живут до конца функции, а поток обработки
    // завершается до её конца.
    let read = unsafe {
        let mut log: EVENT_TRACE_LOGFILEW = std::mem::zeroed();
        log.LoggerName = name.as_mut_ptr();
        log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        log.Anonymous2.EventRecordCallback = Some(on_event);
        log.Context = (&raw mut sums).cast();
        let trace = OpenTraceW(&mut log);
        if trace.Value == u64::MAX {
            stop(handle);
            return Err("Windows не открыла события ядра".into());
        }
        let session = handle.Value;
        // Остановка сеанса заканчивает ProcessTrace
        let timer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds));
            stop(CONTROLTRACE_HANDLE { Value: session });
        });
        let code = ProcessTrace(&trace, 1, std::ptr::null(), std::ptr::null());
        let _ = timer.join();
        CloseTrace(trace);
        code
    };
    if read != ERROR_SUCCESS {
        return Err(format!("События ядра не прочитаны (код {read})"));
    }
    Ok(sums.drivers(&modules()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(start: u64, routine: u64) -> Vec<u8> {
        [start.to_le_bytes(), routine.to_le_bytes()].concat()
    }

    #[test]
    fn events_are_summed_by_driver() {
        let mut s = Sums { ticks: 10.0, ..Sums::default() };
        s.event(68, 2_000, &data(1_000, 0x1010)); // 100 мкс
        s.event(69, 5_500, &data(5_000, 0x1200)); // 50 мкс, другая процедура того же драйвера
        s.event(67, 300, &data(200, 0x2001)); // прерывание, 10 мкс
        s.event(68, 900, &data(800, 0x9999)); // адрес вне модулей
        s.event(68, 100, &data(900, 0x1010)); // конец раньше начала
        s.event(1, 900, &data(800, 0x1010)); // другое событие
        s.event(68, 900, &[1, 2, 3]);
        let m = |base, path: &str| Module { base, size: 0x1000, path: path.into() };
        let out = s.drivers(&[m(0x1000, r"\SystemRoot\System32\drivers\a.sys"), m(0x2000, r"\SystemRoot\System32\drivers\B.sys")]);
        assert_eq!(out.iter().map(|d| d.file.as_str()).collect::<Vec<_>>(), ["a.sys", "B.sys", "неизвестный драйвер"]);
        assert_eq!(out[0].dpc, Work { count: 2, total: 150.0, longest: 100.0 });
        assert_eq!((out[1].isr.count, out[1].isr.longest, out[1].dpc.count), (1, 10.0, 0));
    }

    #[test]
    fn kernel_paths_and_module_list() {
        let root = crate::engine::system_root().display().to_string();
        assert_eq!(disk_path(r"\SystemRoot\System32\drivers\ndis.sys"), format!(r"{root}\System32\drivers\ndis.sys"));
        assert_eq!(disk_path(r"\??\C:\x\y.sys"), r"C:\x\y.sys");
        assert!(title(r"\SystemRoot\System32\drivers\ndis.sys").contains("NDIS"));
        let mut buf = vec![0u8; 8 + 2 * 296];
        buf[0] = 2;
        buf[8 + 16..8 + 24].copy_from_slice(&0xffff_f800_0000_0000u64.to_le_bytes());
        buf[8 + 24..8 + 28].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[8 + 40..8 + 45].copy_from_slice(b"\\a.sy");
        assert_eq!(parse_modules(&buf, 296), [Module { base: 0xffff_f800_0000_0000, size: 0x1000, path: r"\a.sy".into() }], "запись с нулевым адресом пропускается");
    }

    /// Настоящий замер: две секунды, нужны права администратора.
    #[test]
    #[ignore = "читает настоящую систему, нужны права администратора"]
    fn drivers_of_this_computer() {
        let list = measure(2).unwrap();
        for d in list.iter().take(12) {
            println!("{:<22} {:<48} DPC {:>6} · {:>8.0} мкс · до {:>6.1}   ISR {:>6} · {:>7.0} мкс · до {:>5.1}", d.file, d.title, d.dpc.count, d.dpc.total, d.dpc.longest, d.isr.count, d.isr.total, d.isr.longest);
        }
        assert!(list.iter().any(|d| d.file.to_lowercase().starts_with("ntoskrnl") && d.dpc.count > 0), "{list:?}");
        let unknown: u64 = list.iter().filter(|d| d.title.is_empty() && !d.file.ends_with(".sys")).map(|d| d.dpc.count).sum();
        assert_eq!(unknown, 0);
    }
}
