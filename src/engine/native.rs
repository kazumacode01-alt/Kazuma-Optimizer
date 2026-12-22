//! Привилегированные Win32-операции: токен TrustedInstaller, SDDL реестра и служб.
//!
//! Здесь только вызовы Win32. Все изменения идут через методы `Engine`, которые проверяют режим,
//! сохраняют копии и пишут журнал.

use super::RegData;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, GetLastError, HANDLE, HLOCAL, LocalFree, WIN32_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, DACL_SECURITY_INFORMATION, DuplicateTokenEx, ImpersonateLoggedOnUser, LUID_AND_ATTRIBUTES,
    LookupPrivilegeValueW, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, RevertToSelf, SE_PRIVILEGE_ENABLED,
    SecurityImpersonation, TOKEN_ADJUST_PRIVILEGES, TOKEN_ALL_ACCESS, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_PRIVILEGES,
    TOKEN_QUERY, TokenImpersonation,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ, KEY_WOW64_64KEY, REG_OPTION_BACKUP_RESTORE, REG_OPTION_NON_VOLATILE,
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetKeySecurity, RegOpenKeyExW, RegSetKeySecurity,
    RegSetValueExW,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_MANAGER_ALL_ACCESS, SERVICE_ALL_ACCESS, SetServiceObjectSecurity,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcess, OpenProcessToken, OpenThreadToken, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

const KEY_WRITE_ACCESS: u32 = 0x0002_0000 | 0x0008_0000 | 0x0004_0000; // READ_CONTROL | WRITE_OWNER | WRITE_DAC
const REG_OPTION_OPEN: u32 = 0;
const SERVICE_CONNECT: u32 = 0x0001;
const SERVICE_CHANGE: u32 = 0x0004_0000 | 0x0002_0000; // WRITE_DAC | READ_CONTROL
const READ_CONTROL: u32 = 0x0002_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен от Win32 и ещё не закрыт.
        unsafe { CloseHandle(self.0) };
    }
}

fn find_pid(name: &str) -> Option<u32> {
    // SAFETY: снимок процессов закрывается через Handle; структура инициализирована.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return None;
        }
        let _snap = Handle(snap);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        let target = name.to_ascii_lowercase();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if exe.eq_ignore_ascii_case(&target) {
                return Some(entry.th32ProcessID);
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
    }
    None
}

fn open_process(pid: u32) -> Option<Handle> {
    // SAFETY: pid получен из снимка процессов.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid);
        if !h.is_null() {
            return Some(Handle(h));
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        (!h.is_null()).then_some(Handle(h))
    }
}

fn token_of(process: &Handle, first: u32, fallback: u32) -> Option<Handle> {
    // SAFETY: дескриптор процесса открыт с правом запроса.
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process.0, first, &mut tok) != 0 && !tok.is_null() {
            return Some(Handle(tok));
        }
        let mut tok: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process.0, fallback, &mut tok) != 0 && !tok.is_null() {
            return Some(Handle(tok));
        }
    }
    None
}

fn duplicate(token: &Handle) -> Option<Handle> {
    // SAFETY: токен открыт с TOKEN_DUPLICATE; атрибуты не нужны.
    unsafe {
        let mut out: HANDLE = std::ptr::null_mut();
        let ok = DuplicateTokenEx(
            token.0,
            TOKEN_ALL_ACCESS,
            std::ptr::null(),
            SecurityImpersonation,
            TokenImpersonation,
            &mut out,
        );
        (ok != 0 && !out.is_null()).then_some(Handle(out))
    }
}

fn enable_on_token(token: HANDLE, privilege: &str) -> bool {
    // SAFETY: дескриптор токена имеет TOKEN_ADJUST_PRIVILEGES, имя привилегии завершено нулём.
    unsafe {
        let name = wide(privilege);
        let mut luid = windows_sys::Win32::Foundation::LUID { LowPart: 0, HighPart: 0 };
        if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) == 0 {
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0
            && GetLastError() == ERROR_SUCCESS
    }
}

fn process_token() -> Option<Handle> {
    // SAFETY: псевдодескриптор текущего процесса действителен.
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        let h = GetCurrentProcess();
        (OpenProcessToken(h, TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut tok) != 0 && !tok.is_null()).then_some(Handle(tok))
    }
}

pub(crate) fn enable_process_privileges() {
    const PRIVS: [&str; 4] = ["SeDebugPrivilege", "SeBackupPrivilege", "SeRestorePrivilege", "SeTakeOwnershipPrivilege"];
    if let Some(tok) = process_token() {
        for p in PRIVS {
            enable_on_token(tok.0, p);
        }
    }
}

fn enable_thread_privileges() {
    const PRIVS: [&str; 4] = ["SeDebugPrivilege", "SeBackupPrivilege", "SeRestorePrivilege", "SeTakeOwnershipPrivilege"];
    // SAFETY: псевдодескриптор текущего потока действителен; токен потока есть при имперсонации.
    unsafe {
        let mut tok: HANDLE = std::ptr::null_mut();
        let h = GetCurrentThread();
        let mut handle = if OpenThreadToken(h, TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, 0, &mut tok) != 0 && !tok.is_null() {
            Some(Handle(tok))
        } else {
            None
        };
        if handle.is_none() {
            handle = process_token();
        }
        if let Some(t) = handle {
            for p in PRIVS {
                enable_on_token(t.0, p);
            }
        }
    }
}

/// Имперсонация TrustedInstaller: SYSTEM-токен winlogon → токен TrustedInstaller.exe.
pub(super) struct Impersonation {
    token: Handle,
}

impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: поток имперсонирован этим объектом; возвращаем токен процесса.
        unsafe { RevertToSelf() };
        let _ = &self.token;
    }
}

pub(super) fn impersonate_trusted_installer() -> Result<Impersonation, String> {
    enable_process_privileges();
    let ti_pid = find_pid("TrustedInstaller.exe").ok_or("процесс TrustedInstaller.exe не найден")?;
    let win_pid = find_pid("winlogon.exe").ok_or("процесс winlogon.exe не найден")?;
    let ti_proc = open_process(ti_pid).ok_or("TrustedInstaller.exe не открывается")?;
    let win_proc = open_process(win_pid).ok_or("winlogon.exe не открывается")?;

    let sys_tok = token_of(&win_proc, TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_IMPERSONATE, TOKEN_ALL_ACCESS)
        .ok_or("токен SYSTEM не открывается")?;
    let sys_imp = duplicate(&sys_tok).ok_or("токен SYSTEM не дублируется")?;
    // SAFETY: дескриптор токена действителен; имперсонируем поток.
    unsafe {
        if ImpersonateLoggedOnUser(sys_imp.0) == 0 {
            return Err("имперсонация SYSTEM не удалась".into());
        }
    }
    let ti_imp = (|| {
        let ti_tok = token_of(&ti_proc, TOKEN_ALL_ACCESS, TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_IMPERSONATE)
            .ok_or("токен TrustedInstaller не открывается")?;
        duplicate(&ti_tok).ok_or_else(|| "токен TrustedInstaller не дублируется".to_string())
    })();
    // SAFETY: возвращаемся к собственному токену перед имперсонацией TI.
    unsafe { RevertToSelf() };
    let ti_imp = ti_imp?;
    // SAFETY: токен TI действителен; имперсонируем поток.
    unsafe {
        if ImpersonateLoggedOnUser(ti_imp.0) == 0 {
            return Err("имперсонация TrustedInstaller не удалась".into());
        }
    }
    enable_thread_privileges();
    Ok(Impersonation { token: ti_imp })
}

// ----- Реестр -----

fn open_key(sub: &str, access: u32, backup: bool) -> Result<HKEY, WIN32_ERROR> {
    let w = wide(sub);
    let mut key: HKEY = std::ptr::null_mut();
    let options = if backup { REG_OPTION_BACKUP_RESTORE } else { REG_OPTION_OPEN };
    // SAFETY: строка и ключ живут до конца вызова; HKEY закрывается вызывающим.
    let ret = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w.as_ptr(),
            options,
            access | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if ret == ERROR_SUCCESS && !key.is_null() { Ok(key) } else { Err(ret) }
}

fn open_for_acl(sub: &str) -> Option<HKEY> {
    let tries = [
        (KEY_WRITE_ACCESS | KEY_ALL_ACCESS, true),
        (KEY_WRITE_ACCESS | KEY_ALL_ACCESS, false),
        (KEY_WRITE_ACCESS, true),
        (KEY_WRITE_ACCESS, false),
        (0x0004_0000, false), // WRITE_DAC
    ];
    for (access, backup) in tries {
        if let Ok(h) = open_key(sub, access, backup) {
            return Some(h);
        }
    }
    None
}

fn open_or_create_for_write(sub: &str) -> Result<HKEY, WIN32_ERROR> {
    if let Ok(h) = open_key(sub, KEY_ALL_ACCESS, true) {
        return Ok(h);
    }
    let w = wide(sub);
    for backup in [true, false] {
        let mut key: HKEY = std::ptr::null_mut();
        let mut disp = 0u32;
        let options = if backup { REG_OPTION_BACKUP_RESTORE } else { REG_OPTION_NON_VOLATILE };
        // SAFETY: строка и ключ живут до конца вызова; HKEY закрывается вызывающим.
        let ret = unsafe {
            RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                w.as_ptr(),
                0,
                std::ptr::null(),
                options,
                KEY_ALL_ACCESS | KEY_WOW64_64KEY,
                std::ptr::null(),
                &mut key,
                &mut disp,
            )
        };
        if ret == ERROR_SUCCESS && !key.is_null() {
            return Ok(key);
        }
    }
    // Последняя попытка: обычное чтение/запись без BACKUP_RESTORE.
    open_key(sub, KEY_ALL_ACCESS, false)
}

pub(super) fn set_value(sub: &str, name: &str, value: &RegData) -> Result<(), String> {
    let raw = value.to_raw();
    let data = raw.bytes.as_ref();
    let key = open_or_create_for_write(sub).map_err(|e| format!("RegOpenKey/RegCreateKey: ошибка {e}"))?;
    let wname = wide(name);
    // SAFETY: буфер значения и имя живут до конца вызова.
    let ret = unsafe { RegSetValueExW(key, wname.as_ptr(), 0, raw.vtype as u32, data.as_ptr(), data.len() as u32) };
    // SAFETY: key открыт выше.
    unsafe { RegCloseKey(key) };
    if ret == ERROR_SUCCESS { Ok(()) } else { Err(format!("RegSetValueEx: ошибка {ret}")) }
}

pub(super) fn delete_value(sub: &str, name: &str) -> Result<(), String> {
    let key = open_key(sub, KEY_ALL_ACCESS, true).map_err(|e| format!("RegOpenKey: ошибка {e}"))?;
    let wname = wide(name);
    // SAFETY: буфер имени живёт до конца вызова.
    let ret = unsafe { RegDeleteValueW(key, wname.as_ptr()) };
    // SAFETY: key открыт выше.
    unsafe { RegCloseKey(key) };
    if ret == ERROR_SUCCESS { Ok(()) } else { Err(format!("RegDeleteValue: ошибка {ret}")) }
}

pub(super) fn delete_tree(sub: &str) -> Result<(), String> {
    let w = wide(sub);
    // SAFETY: строка живёт до конца вызова.
    let ret = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, w.as_ptr()) };
    if ret == ERROR_SUCCESS { Ok(()) } else { Err(format!("RegDeleteTree: ошибка {ret}")) }
}

pub(super) fn create_key(sub: &str) -> Result<(), String> {
    let key = open_or_create_for_write(sub).map_err(|e| format!("RegCreateKey: ошибка {e}"))?;
    // SAFETY: key открыт выше.
    unsafe { RegCloseKey(key) };
    Ok(())
}

pub(super) fn get_key_sddl(sub: &str) -> Option<String> {
    let key = open_key(sub, KEY_READ | READ_CONTROL, true)
        .or_else(|_| open_key(sub, KEY_READ | READ_CONTROL, false))
        .or_else(|_| open_key(sub, READ_CONTROL, true))
        .ok()?;
    let info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    // SAFETY: при первом вызове с нулевым буфером функция возвращает нужный размер.
    unsafe {
        let mut size = 0u32;
        let ret = RegGetKeySecurity(key, info, std::ptr::null_mut(), &mut size);
        if (ret != ERROR_INSUFFICIENT_BUFFER && ret != ERROR_SUCCESS) || size == 0 {
            RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ret = RegGetKeySecurity(key, info, buf.as_mut_ptr().cast::<c_void>(), &mut size);
        RegCloseKey(key);
        if ret != ERROR_SUCCESS {
            return None;
        }
        sddl_from_sd(buf.as_ptr().cast_mut().cast::<c_void>(), info)
    }
}

fn sddl_from_sd(sd: PSECURITY_DESCRIPTOR, info: u32) -> Option<String> {
    let mut out: *mut u16 = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: sd — корректный self-relative descriptor; строка освобождается LocalFree.
    unsafe {
        if ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, info, &mut out, &mut len) == 0
            || out.is_null()
        {
            return None;
        }
        let mut width = 0usize;
        while *out.add(width) != 0 {
            width += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(out, width));
        LocalFree(out.cast::<c_void>() as HLOCAL);
        Some(s)
    }
}

fn sddl_to_sd(sddl: &str) -> Option<PSECURITY_DESCRIPTOR> {
    let w = wide(sddl);
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let mut size = 0u32;
    // SAFETY: строка SDDL завершена нулём; дескриптор освобождается через LocalFree.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, &mut size) == 0
            || sd.is_null()
        {
            return None;
        }
    }
    Some(sd)
}

pub(super) fn set_key_sddl(sub: &str, sddl: &str) -> bool {
    let sd = match sddl_to_sd(sddl) {
        Some(sd) => sd,
        None => return false,
    };
    let mut ok = false;
    if let Some(key) = open_for_acl(sub) {
        let info = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        // SAFETY: sd корректный; если владелец не меняется — пробуем только DACL.
        unsafe {
            let mut ret = RegSetKeySecurity(key, info, sd);
            if ret != ERROR_SUCCESS {
                ret = RegSetKeySecurity(key, DACL_SECURITY_INFORMATION, sd);
            }
            RegCloseKey(key);
            ok = ret == ERROR_SUCCESS;
        }
    }
    // SAFETY: sd получен от ConvertString... и больше не нужен.
    unsafe { LocalFree(sd) };
    ok
}

pub(super) fn sddl_to_bytes(sddl: &str) -> Option<Vec<u8>> {
    let w = wide(sddl);
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: строка SDDL завершена нулём; дескриптор освобождается LocalFree.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, &mut len) == 0
            || sd.is_null()
        {
            return None;
        }
        let bytes = std::slice::from_raw_parts(sd.cast::<u8>(), len as usize).to_vec();
        LocalFree(sd);
        Some(bytes)
    }
}

pub(super) fn sddl_from_bytes(bytes: &[u8]) -> Option<String> {
    // SAFETY: байты значения Security — self-relative descriptor, проверяется преобразованием.
    sddl_from_sd(bytes.as_ptr().cast_mut().cast::<c_void>(), DACL_SECURITY_INFORMATION)
}

// ----- Службы (SCM) -----

pub(super) fn set_service_sddl(service: &str, sddl: &str) -> bool {
    let Some(sd) = sddl_to_sd(sddl) else { return false };
    let name = wide(service);
    // SAFETY: строки и дескриптор живут до конца вызова; все handle-ы закрываются.
    unsafe {
        let mut ok = false;
        for manager_access in [SC_MANAGER_ALL_ACCESS, SERVICE_CONNECT] {
            let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), manager_access);
            if scm.is_null() {
                continue;
            }
            for service_access in [SERVICE_ALL_ACCESS, SERVICE_CHANGE] {
                let svc = OpenServiceW(scm, name.as_ptr(), service_access);
                if !svc.is_null() {
                    if SetServiceObjectSecurity(svc, DACL_SECURITY_INFORMATION, sd) != 0 {
                        ok = true;
                    }
                    CloseServiceHandle(svc);
                }
                if ok {
                    break;
                }
            }
            CloseServiceHandle(scm);
            if ok {
                break;
            }
        }
        LocalFree(sd);
        ok
    }
}

