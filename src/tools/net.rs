//! Сеть через WinAPI, только чтение: пинги (в том числе с ограниченным временем жизни), маршрут до шлюза,
//! счётчики адаптера и TXT-записи DNS. Прав администратора не требуется.

use std::net::Ipv4Addr;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::NetworkManagement::Dns::{DNS_QUERY_STANDARD, DNS_RECORDW, DNS_TYPE_TEXT, DnsFree, DnsFreeRecordList, DnsQuery_W};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetBestRoute, GetIfEntry2, ICMP_ECHO_REPLY, IF_TYPE_IEEE80211, IP_OPTION_INFORMATION, IP_SUCCESS, IP_TTL_EXPIRED_TRANSIT, IcmpCloseHandle,
    IcmpCreateFile, IcmpSendEcho2, MIB_IF_ROW2, MIB_IPFORWARDROW,
};

/// Ответ на пинг.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Адресат ответил: время, мс.
    Echo(u32),
    /// Время жизни истекло на узле с этим адресом.
    Expired(Ipv4Addr),
    Lost,
}

fn raw(ip: Ipv4Addr) -> u32 {
    u32::from_ne_bytes(ip.octets())
}

fn from_raw(v: u32) -> Ipv4Addr {
    Ipv4Addr::from(v.to_ne_bytes())
}

/// Один пинг. Блокирует поток до ответа или до истечения `timeout_ms`.
pub fn ping(ip: Ipv4Addr, ttl: u8, timeout_ms: u32) -> Reply {
    let data = [0x4Bu8; 32];
    let mut buf = vec![0u8; size_of::<ICMP_ECHO_REPLY>() + data.len() + 64];
    let opts = IP_OPTION_INFORMATION { Ttl: ttl, ..Default::default() };
    // SAFETY: буфер ответа больше минимального размера, описатель закрывается; данные запроса живут до конца вызова.
    unsafe {
        let h = IcmpCreateFile();
        if h == INVALID_HANDLE_VALUE {
            return Reply::Lost;
        }
        let n = IcmpSendEcho2(
            h,
            std::ptr::null_mut(),
            None,
            std::ptr::null(),
            raw(ip),
            data.as_ptr().cast(),
            data.len() as u16,
            &opts,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            timeout_ms,
        );
        IcmpCloseHandle(h);
        if n == 0 {
            return Reply::Lost;
        }
        let r = &*buf.as_ptr().cast::<ICMP_ECHO_REPLY>();
        match r.Status {
            IP_SUCCESS if from_raw(r.Address) == ip => Reply::Echo(r.RoundTripTime),
            IP_TTL_EXPIRED_TRANSIT => Reply::Expired(from_raw(r.Address)),
            _ => Reply::Lost,
        }
    }
}

/// Шлюз и номер интерфейса, через которые идёт трафик к адресу.
pub fn route(to: Ipv4Addr) -> Option<(Option<Ipv4Addr>, u32)> {
    let mut row = MIB_IPFORWARDROW::default();
    // SAFETY: структура заполняется функцией.
    let ok = unsafe { GetBestRoute(raw(to), 0, &mut row) } == 0;
    let hop = from_raw(row.dwForwardNextHop);
    ok.then(|| ((!hop.is_unspecified()).then_some(hop), row.dwForwardIfIndex))
}

#[derive(Clone, Debug, Default)]
pub struct Interface {
    pub name: String,
    pub wifi: bool,
    pub speed_mbps: u64,
    pub received: u64,
    pub sent: u64,
}

pub fn interface(index: u32) -> Option<Interface> {
    let mut row = MIB_IF_ROW2 { InterfaceIndex: index, ..Default::default() };
    // SAFETY: номер интерфейса задан, остальное заполняет функция.
    if unsafe { GetIfEntry2(&mut row) } != 0 {
        return None;
    }
    let len = row.Alias.iter().position(|c| *c == 0).unwrap_or(row.Alias.len());
    Some(Interface {
        name: String::from_utf16_lossy(&row.Alias[..len]),
        wifi: row.Type == IF_TYPE_IEEE80211,
        speed_mbps: row.ReceiveLinkSpeed / 1_000_000,
        received: row.InOctets,
        sent: row.OutOctets,
    })
}

/// Строки TXT-записи. `None` — запись не найдена.
pub fn txt(name: &str) -> Option<String> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut rec: *mut DNS_RECORDW = std::ptr::null_mut();
    // SAFETY: имя завершается нулём; список записей освобождается DnsFree.
    unsafe {
        let status = DnsQuery_W(wide.as_ptr(), DNS_TYPE_TEXT, DNS_QUERY_STANDARD, std::ptr::null_mut(), (&mut rec as *mut *mut DNS_RECORDW).cast(), std::ptr::null_mut());
        if status != 0 || rec.is_null() {
            return None;
        }
        let mut out = None;
        let mut cur = rec;
        while !cur.is_null() && out.is_none() {
            if (*cur).wType == DNS_TYPE_TEXT {
                let t = &(*cur).Data.TXT;
                let strings = std::slice::from_raw_parts(t.pStringArray.as_ptr(), t.dwStringCount as usize);
                let joined: String = strings.iter().map(|p| super::wide_string(*p)).collect();
                out = Some(joined);
            }
            cur = (*cur).pNext;
        }
        DnsFree(rec.cast(), DnsFreeRecordList);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_answers() {
        assert!(matches!(ping(Ipv4Addr::LOCALHOST, 64, 500), Reply::Echo(_)));
        assert!(route(Ipv4Addr::new(1, 1, 1, 1)).is_some_and(|(_, i)| i > 0) || route(Ipv4Addr::new(1, 1, 1, 1)).is_none());
    }
}
