//! Замер прерываний (ISR) и отложенных вызовов драйверов (DPC) по ядрам. Только чтение счётчиков ядра.

use std::time::{Duration, Instant};
use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, NtQueryTimerResolution, SystemInterruptInformation, SystemProcessorPerformanceInformation,
};

/// Полная раскладка SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION (в заголовках Windows часть полей скрыта).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CpuTimes {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupts: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CpuInterrupts {
    context_switches: u32,
    dpc_count: u32,
    dpc_rate: u32,
    time_increment: u32,
    dpc_bypass: u32,
    apc_bypass: u32,
}

fn query<T: Copy + Default>(class: i32) -> Vec<T> {
    let n = std::thread::available_parallelism().map_or(64, usize::from).max(1);
    let mut buf = vec![T::default(); n];
    let mut len = 0u32;
    // SAFETY: буфер на n элементов, его размер передан; ядро пишет не больше.
    let status = unsafe { NtQuerySystemInformation(class, buf.as_mut_ptr().cast(), (n * size_of::<T>()) as u32, &mut len) };
    if status < 0 {
        return vec![];
    }
    buf.truncate(len as usize / size_of::<T>());
    buf
}

#[derive(Clone, Debug, PartialEq)]
pub struct Core {
    pub cpu: usize,
    pub busy: f64,
    pub dpc: f64,
    pub isr: f64,
    pub dpc_rate: f64,
    pub int_rate: f64,
}

/// Разрешение системного таймера, мс: самое грубое, самое точное, текущее.
pub fn timer_resolution() -> Option<(f64, f64, f64)> {
    let (mut coarse, mut fine, mut cur) = (0u32, 0u32, 0u32);
    // SAFETY: функция только заполняет три числа.
    let ok = unsafe { NtQueryTimerResolution(&mut coarse, &mut fine, &mut cur) } >= 0;
    ok.then(|| (f64::from(coarse) / 10_000.0, f64::from(fine) / 10_000.0, f64::from(cur) / 10_000.0))
}

/// Два снимка счётчиков с паузой между ними.
pub fn measure(seconds: u64) -> Vec<Core> {
    let (t0, i0, s0) = (query::<CpuTimes>(SystemProcessorPerformanceInformation), query::<CpuInterrupts>(SystemInterruptInformation), Instant::now());
    std::thread::sleep(Duration::from_secs(seconds));
    let (t1, i1) = (query::<CpuTimes>(SystemProcessorPerformanceInformation), query::<CpuInterrupts>(SystemInterruptInformation));
    let secs = s0.elapsed().as_secs_f64();
    let mut out = vec![];
    for (cpu, (a, b)) in t0.iter().zip(&t1).enumerate() {
        // Время ядра включает простой
        let total = ((b.kernel - a.kernel) + (b.user - a.user)) as f64;
        if total <= 0.0 {
            continue;
        }
        let dpcs = match (i0.get(cpu), i1.get(cpu)) {
            (Some(x), Some(y)) => f64::from(y.dpc_count.wrapping_sub(x.dpc_count)),
            _ => 0.0,
        };
        out.push(Core {
            cpu,
            busy: (100.0 - 100.0 * (b.idle - a.idle) as f64 / total).clamp(0.0, 100.0),
            dpc: 100.0 * (b.dpc - a.dpc) as f64 / total,
            isr: 100.0 * (b.interrupt - a.interrupt) as f64 / total,
            dpc_rate: dpcs / secs,
            int_rate: f64::from(b.interrupts.wrapping_sub(a.interrupts)) / secs,
        });
    }
    out
}

/// Вывод по замеру: ядро с наибольшей нагрузкой драйверов и её доля.
pub fn verdict(cores: &[Core]) -> (Option<usize>, String, bool) {
    let total: f64 = cores.iter().map(|c| c.dpc + c.isr).sum();
    let Some(top) = cores.iter().max_by(|a, b| (a.dpc + a.isr).total_cmp(&(b.dpc + b.isr))) else {
        return (None, "Счётчики не прочитаны.".into(), false);
    };
    let share = if total > 0.0 { 100.0 * (top.dpc + top.isr) / total } else { 0.0 };
    match () {
        () if total < 0.5 => (None, "Драйверы почти не нагружают процессор — прерываний и DPC мало.".into(), true),
        () if share > 60.0 && cores.len() > 2 => (
            Some(top.cpu),
            format!("{share:.0} % всей работы драйверов — на ядре {}. Разнесите устройства по ядрам на странице «Прерывания устройств и MSI».", top.cpu),
            false,
        ),
        () => (Some(top.cpu), format!("Работа драйверов распределена: больше всего на ядре {} ({share:.0} %).", top.cpu), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core(cpu: usize, dpc: f64, isr: f64) -> Core {
        Core { cpu, busy: 5.0, dpc, isr, dpc_rate: 0.0, int_rate: 0.0 }
    }

    #[test]
    fn finds_overloaded_core() {
        let (top, text, ok) = verdict(&[core(0, 2.0, 1.0), core(1, 0.1, 0.0), core(2, 0.1, 0.0), core(3, 0.1, 0.1)]);
        assert_eq!(top, Some(0));
        assert!(!ok && text.contains("ядре 0"));
        assert!(verdict(&[core(0, 0.1, 0.0), core(1, 0.1, 0.0)]).2);
    }

    #[test]
    fn reads_this_computer() {
        // Чтение счётчиков безопасно и не требует прав администратора
        assert!(!query::<CpuTimes>(SystemProcessorPerformanceInformation).is_empty());
        assert!(timer_resolution().is_some_and(|(c, f, _)| c >= f));
    }
}
