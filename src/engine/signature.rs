//! Проверка скачанных файлов: цифровая подпись издателя (Authenticode) и контрольная сумма SHA-256.

use super::Res;
use std::io::Read;
use std::path::Path;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};

/// Чем подтверждается скачанный файл. Хотя бы одно из двух есть у каждой программы.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trust {
    /// Сумма из каталога winget или из выпуска на GitHub.
    pub sha256: Option<String>,
    /// Часть названия издателя в цифровой подписи.
    pub signer: Option<&'static str>,
}

/// SHA-256 файла строчными шестнадцатеричными цифрами.
pub fn sha256(path: &Path) -> Res<String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Файл не прочитан: {e}"))?;
    let len = u32::try_from(bytes.len()).map_err(|_| "Файл больше 4 ГБ")?;
    let mut out = [0u8; 32];
    // SAFETY: длины обоих буферов переданы честно, результат SHA-256 занимает 32 байта.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), len, out.as_mut_ptr(), 32) };
    if status != 0 {
        return Err(format!("Контрольная сумма не посчитана (код {status:#x})"));
    }
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Издатель из цифровой подписи программы или установщика MSI. Ошибка — подписи нет, файл изменён после
/// подписания или Windows не доверяет сертификату. Отзыв сертификата не запрашивается, как и при загрузке.
pub fn signer(path: &Path) -> Res<String> {
    let name: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO { cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32, pcwszFilePath: name.as_ptr(), ..Default::default() };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: структуры живут до конца функции; состояние проверки закрывается вторым вызовом. Указатели из
    // состояния читаются до его закрытия и проверяются на нуль.
    unsafe {
        let status = WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        let publisher = (|| {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            if provider.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
            if signer.is_null() {
                return None;
            }
            let cert = WTHelperGetProvCertFromChain(signer, 0);
            if cert.is_null() {
                return None;
            }
            let mut buf = [0u16; 256];
            let n = CertGetNameStringW((*cert).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, std::ptr::null(), buf.as_mut_ptr(), buf.len() as u32);
            (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
        })();
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast());
        match status {
            0 => publisher.ok_or_else(|| "в цифровой подписи не указан издатель".into()),
            // TRUST_E_NOSIGNATURE, TRUST_E_BAD_DIGEST
            -2_146_762_496 => Err("нет цифровой подписи".into()),
            -2_146_869_232 => Err("файл изменён после подписания".into()),
            code => Err(format!("Windows не доверяет цифровой подписи (код {code:#x})")),
        }
    }
}

impl Trust {
    pub fn signed(signer: &'static str) -> Self {
        Self { signer: Some(signer), sha256: None }
    }

    /// Сверяет контрольную сумму скачанного файла, а у программы и MSI — ещё и издателя. Подписи программ из
    /// архива проверяет `check_folder` после распаковки.
    pub fn check(&self, path: &Path) -> Res {
        if let Some(want) = &self.sha256 {
            let have = sha256(path)?;
            if !have.eq_ignore_ascii_case(want) {
                return Err("Контрольная сумма скачанного файла не совпала с опубликованной. Файл удалён".into());
            }
        }
        match self.signer {
            Some(want) if !is_zip(path) => self.check_signer(path, want),
            _ => Ok(()),
        }
    }

    fn check_signer(&self, path: &Path, want: &str) -> Res {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let have = signer(path).map_err(|why| format!("{file}: {why}. Ожидалась подпись «{want}». Файл удалён"))?;
        if have.to_lowercase().contains(&want.to_lowercase()) { Ok(()) } else { Err(format!("{file}: подписан «{have}», а не «{want}». Файл удалён")) }
    }

    /// Все программы распакованного архива подписаны ожидаемым издателем.
    pub fn check_folder(&self, dir: &Path) -> Res {
        let Some(want) = self.signer else { return Ok(()) };
        let mut stack = vec![dir.to_path_buf()];
        let mut found = 0;
        while let Some(d) = stack.pop() {
            for f in std::fs::read_dir(&d).map_err(|e| format!("Архив не прочитан: {e}"))?.flatten() {
                let p = f.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| ["exe", "msi", "dll", "sys"].iter().any(|e| x.eq_ignore_ascii_case(e))) {
                    self.check_signer(&p, want)?;
                    found += 1;
                }
            }
        }
        if found > 0 { Ok(()) } else { Err("В архиве нет программы".into()) }
    }
}

/// Первые байты файла: `None` — файла нет или он меньше 10 КБ (это страница с ошибкой, а не программа).
fn head(path: &Path) -> Option<[u8; 2]> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut b = [0u8; 2];
    (f.metadata().ok()?.len() > 10 * 1024 && f.read_exact(&mut b).is_ok()).then_some(b)
}

fn is_zip(path: &Path) -> bool {
    head(path).is_some_and(|b| &b == b"PK")
}

/// Скачанный файл похож на программу или архив, а не на страницу с ошибкой.
pub(super) fn looks_like_program(path: &Path) -> bool {
    head(path).is_some_and(|b| matches!(&b, b"MZ" | b"PK" | [0xD0, 0xCF]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_and_publisher_are_checked() {
        let dir = std::env::temp_dir().join(format!("kazuma-sign-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("abc.txt");
        std::fs::write(&file, "abc").unwrap();
        assert_eq!(sha256(&file).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let sum = |s: &str| Trust { sha256: Some(s.into()), signer: None };
        assert!(sum("BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD").check(&file).is_ok());
        assert!(sum("00").check(&file).unwrap_err().contains("не совпала"));

        let unsigned = std::env::current_exe().unwrap();
        assert!(signer(&unsigned).unwrap_err().contains("нет цифровой подписи"));
        assert!(Trust::signed("Microsoft").check(&unsigned).unwrap_err().contains("Ожидалась подпись"));
        // Ядро Windows подписано внутри самого файла, а не в каталоге подписей
        let kernel = super::super::system_root().join(r"System32\ntoskrnl.exe");
        let name = signer(&kernel).unwrap();
        assert!(name.contains("Microsoft"), "{name}");
        assert!(Trust::signed("Microsoft").check(&kernel).is_ok());
        assert!(Trust::signed("Valve").check(&kernel).unwrap_err().contains("а не «Valve»"));
        // Изменённый байт ломает подпись
        let mut bytes = std::fs::read(&kernel).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        let folder = dir.join("unpacked");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(Trust::signed("Microsoft").check_folder(&folder).unwrap_err().contains("нет программы"));
        std::fs::write(folder.join("broken.exe"), bytes).unwrap();
        assert!(Trust::signed("Microsoft").check_folder(&folder).unwrap_err().contains("изменён после подписания"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
