//! Подключённые устройства и их место в дереве устройств Windows (Configuration Manager). Только чтение.

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_DEVICEDESC, CM_DRP_FRIENDLYNAME, CM_DRP_SERVICE, CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_DevNode_Registry_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_Get_Device_IDW, CM_Get_Parent, CM_Locate_DevNodeW, CR_SUCCESS,
};

pub const MOUSE: &str = "{4d36e96f-e325-11ce-bfc1-08002be10318}";
pub const KEYBOARD: &str = "{4d36e96b-e325-11ce-bfc1-08002be10318}";
pub const BIOMETRIC: &str = "{53d29ef7-377c-4d14-864b-eb3a85769359}";
pub const CAMERA: &str = "{ca3e7ab9-b4c3-4ae6-8251-579ef933890f}";
/// Сканеры, а в старых сборках и камеры.
pub const IMAGE: &str = "{6bdd1fc6-810f-11d0-bec7-08002be2092f}";
pub const SMART_CARD_READER: &str = "{50dd5230-ba8a-11d1-bf5d-0000f805f530}";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn narrow(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

/// Устройства класса, которые подключены сейчас: «HID\VID_046D&PID_C547&MI_00\7&1a2b…».
pub fn present(class: &str) -> Vec<String> {
    let filter = wide(class);
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    // SAFETY: фильтр завершается нулём; второй вызов получает буфер того размера, который назвал первый.
    let buf = unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) != CR_SUCCESS {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize + 1];
        if CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), buf.len() as u32, flags) != CR_SUCCESS {
            return vec![];
        }
        buf
    };
    // Строки идут подряд, после каждой — нуль, в конце списка — ещё один
    buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

fn node(id: &str) -> Option<u32> {
    let id = wide(id);
    let mut n = 0;
    // SAFETY: имя завершается нулём, результат — одно число.
    (unsafe { CM_Locate_DevNodeW(&mut n, id.as_ptr(), 0) } == CR_SUCCESS).then_some(n)
}

/// Устройство, к которому подключено это: порт, концентратор, контроллер.
pub fn parent(id: &str) -> Option<String> {
    let mut up = 0;
    let mut buf = [0u16; 512];
    // SAFETY: размеры буферов переданы честно.
    let ok = unsafe { CM_Get_Parent(&mut up, node(id)?, 0) == CR_SUCCESS && CM_Get_Device_IDW(up, buf.as_mut_ptr(), buf.len() as u32, 0) == CR_SUCCESS };
    ok.then(|| narrow(&buf)).filter(|s| !s.is_empty())
}

fn property(id: &str, property: u32) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: длина буфера передана в байтах, как требует функция.
    let ok = unsafe { CM_Get_DevNode_Registry_PropertyW(node(id)?, property, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len, 0) } == CR_SUCCESS;
    ok.then(|| narrow(&buf)).filter(|s| !s.trim().is_empty())
}

/// Название, которое устройство USB сообщает о себе: «G PRO X SUPERLIGHT».
pub fn bus_name(id: &str) -> Option<String> {
    use windows_sys::Win32::Devices::Properties::DEVPKEY_Device_BusReportedDeviceDesc;
    let mut buf = [0u16; 512];
    let (mut kind, mut len) = (0u32, size_of_val(&buf) as u32);
    // SAFETY: длина буфера передана в байтах, как требует функция.
    let ok = unsafe { CM_Get_DevNode_PropertyW(node(id)?, &DEVPKEY_Device_BusReportedDeviceDesc, &mut kind, buf.as_mut_ptr().cast(), &mut len, 0) } == CR_SUCCESS;
    ok.then(|| narrow(&buf).trim().to_string()).filter(|s| !s.is_empty())
}

/// Название на языке Windows.
pub fn name(id: &str) -> Option<String> {
    property(id, CM_DRP_FRIENDLYNAME).or_else(|| property(id, CM_DRP_DEVICEDESC))
}

/// Служба драйвера: «usbvideo», «HidUsb».
pub fn driver(id: &str) -> Option<String> {
    property(id, CM_DRP_SERVICE)
}

/// Все устройства выше по дереву: от ближайшего к корню.
pub fn ancestors(id: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut next = parent(id);
    // Глубже двух десятков уровней дерево не бывает: защита от зацикливания
    while let Some(p) = next.filter(|_| out.len() < 24) {
        next = parent(&p);
        out.push(p);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Дерево устройств читается без прав администратора, у каждого устройства путь ведёт к корню.
    #[test]
    fn device_tree_leads_to_the_root() {
        assert!(present("{00000000-0000-0000-0000-000000000000}").is_empty());
        assert!(parent("USB\\НЕТ_ТАКОГО\\1").is_none() && name("USB\\НЕТ_ТАКОГО\\1").is_none());
        for id in present(KEYBOARD).into_iter().chain(present(MOUSE)) {
            let up = ancestors(&id);
            assert!(up.last().is_some_and(|r| r.to_uppercase().starts_with("HTREE\\ROOT")), "{id}: {up:?}");
        }
    }
}
