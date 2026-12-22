//! Профили драйвера NVIDIA через NvAPI (раздел DRS): чтение и запись без сторонних программ.
//!
//! `nvapi64.dll` отдаёт функции по номеру через `nvapi_QueryInterface`. Часть параметров, например режим
//! низкой задержки, обычные функции DRS не показывают. Поэтому сначала берутся расширенные варианты, а если
//! драйвер их не знает — обычные. Сеанс DRS живёт в памяти программы: база драйвера меняется только
//! вызовом SaveSettings.

use super::value::{hex, unhex};
use super::{Engine, Level, Mode, Res};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::path::PathBuf;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

/// Глобальные настройки панели NVIDIA лежат в базовом профиле.
pub const BASE_PROFILE: &str = "Base Profile";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrsData {
    Dword(u32),
    Binary(Vec<u8>),
    Text(String),
}

/// Параметр профиля. `None` — значения нет, действует значение драйвера.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrsValue {
    pub profile: String,
    pub id: u32,
    pub value: Option<DrsData>,
}

/// Что задано в профилях сейчас. Значения самого драйвера сюда не входят.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrsState {
    /// Профили, которые есть в драйвере.
    pub present: BTreeSet<String>,
    pub values: BTreeMap<(String, u32), DrsData>,
}

/// Прочитанное состояние с отметкой времени файлов базы.
pub(super) type Cache = std::cell::RefCell<Option<(String, DrsState)>>;

impl DrsData {
    fn encode(&self) -> String {
        match self {
            Self::Dword(v) => format!("dword:{v:08X}"),
            Self::Binary(b) => format!("hex:{}", hex(b)),
            Self::Text(s) => format!("text:{s}"),
        }
    }

    fn decode(s: &str) -> Option<Self> {
        let (kind, v) = s.split_once(':')?;
        Some(match kind {
            "dword" => Self::Dword(u32::from_str_radix(v, 16).ok()?),
            "hex" => Self::Binary(unhex(v)?),
            "text" => Self::Text(v.into()),
            _ => return None,
        })
    }
}

impl DrsValue {
    pub fn new(profile: &str, id: u32, value: Option<DrsData>) -> Self {
        Self { profile: profile.into(), id, value }
    }

    pub fn key(&self) -> (String, u32) {
        (self.profile.clone(), self.id)
    }

    /// Для резервной копии в state.json.
    pub fn to_json(&self) -> Value {
        json!({ "Profile": self.profile, "Id": self.id, "Value": self.value.as_ref().map(DrsData::encode) })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let value = match v.get("Value") {
            None | Some(Value::Null) => None,
            Some(x) => Some(DrsData::decode(x.as_str()?)?),
        };
        Some(Self { profile: v.get("Profile")?.as_str()?.into(), id: u32::try_from(v.get("Id")?.as_u64()?).ok()?, value })
    }
}

// ----- NvAPI -----

type Handle = *mut c_void;

/// Объединение значения: число, строка UTF-16 или длина и до 4096 байт данных.
const UNION: usize = 1025;
const NAME: usize = 2048;

/// NVDRS_SETTING_V1.
#[repr(C)]
#[derive(Clone)]
struct Setting {
    version: u32,
    name: [u16; NAME],
    id: u32,
    kind: u32,
    location: u32,
    /// 0 — значение задано пользователем.
    current_predefined: u32,
    predefined_valid: u32,
    predefined: [u32; UNION],
    current: [u32; UNION],
}

const VERSION: u32 = size_of::<Setting>() as u32 | 1 << 16;
const _: () = assert!(size_of::<Setting>() == 12320);

const KIND_DWORD: u32 = 0;
const KIND_BINARY: u32 = 1;
const KIND_STRING: u32 = 2;
const KIND_WSTRING: u32 = 3;

impl Setting {
    fn new(id: u32) -> Self {
        Self { version: VERSION, name: [0; NAME], id, kind: KIND_DWORD, location: 0, current_predefined: 0, predefined_valid: 0, predefined: [0; UNION], current: [0; UNION] }
    }

    fn with(id: u32, value: &DrsData) -> Self {
        let mut s = Self::new(id);
        let pack = |s: &mut Self, from: usize, bytes: &[u8]| {
            for (slot, c) in s.current[from..].iter_mut().zip(bytes.chunks(4)) {
                let mut w = [0u8; 4];
                w[..c.len()].copy_from_slice(c);
                *slot = u32::from_le_bytes(w);
            }
        };
        match value {
            DrsData::Dword(v) => s.current[0] = *v,
            DrsData::Binary(b) => {
                s.kind = KIND_BINARY;
                let b = &b[..b.len().min(4 * (UNION - 1))];
                s.current[0] = b.len() as u32;
                pack(&mut s, 1, b);
            }
            DrsData::Text(t) => {
                s.kind = KIND_WSTRING;
                let bytes: Vec<u8> = t.encode_utf16().take(NAME - 1).flat_map(u16::to_le_bytes).collect();
                pack(&mut s, 0, &bytes);
            }
        }
        s
    }

    fn value(&self) -> Option<DrsData> {
        let bytes = |from: usize| self.current[from..].iter().flat_map(|w| w.to_le_bytes());
        Some(match self.kind {
            KIND_DWORD => DrsData::Dword(self.current[0]),
            KIND_BINARY => DrsData::Binary(bytes(1).take(self.current[0] as usize).collect()),
            KIND_STRING | KIND_WSTRING => {
                let raw: Vec<u8> = bytes(0).collect();
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
                DrsData::Text(String::from_utf16_lossy(&units))
            }
            _ => return None,
        })
    }
}

/// Функции NvAPI. На x64 соглашение о вызове одно, лишние аргументы обычным вариантам не мешают.
#[derive(Clone, Copy)]
struct Api {
    create: unsafe extern "C" fn(*mut Handle) -> i32,
    destroy: unsafe extern "C" fn(Handle) -> i32,
    load: unsafe extern "C" fn(Handle) -> i32,
    save: unsafe extern "C" fn(Handle) -> i32,
    base: unsafe extern "C" fn(Handle, *mut Handle) -> i32,
    find: unsafe extern "C" fn(Handle, *const u16, *mut Handle) -> i32,
    list: unsafe extern "C" fn(Handle, Handle, u32, *mut u32, *mut Setting) -> i32,
    set: unsafe extern "C" fn(Handle, Handle, *mut Setting, u32, u32) -> i32,
    reset: unsafe extern "C" fn(Handle, Handle, u32) -> i32,
    delete: unsafe extern "C" fn(Handle, Handle, u32) -> i32,
}

impl Api {
    /// `None` — драйвера NVIDIA нет или он не отвечает.
    fn get() -> Option<Self> {
        static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
        *API.get_or_init(Self::init)
    }

    fn init() -> Option<Self> {
        let dll: Vec<u16> = "nvapi64.dll".encode_utf16().chain([0]).collect();
        // SAFETY: библиотека берётся только из System32 и не выгружается до конца работы программы.
        let query = unsafe {
            let module = LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() {
                return None;
            }
            let f = GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast())?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(u32) -> *const c_void>(f)
        };
        // Первый номер, который знает драйвер: расширенный вариант, затем обычный
        let find = |ids: &[u32]| {
            // SAFETY: функция только возвращает адрес по номеру.
            ids.iter().map(|id| unsafe { query(*id) }).find(|p| !p.is_null())
        };
        // SAFETY: номера и сигнатуры функций соответствуют заголовкам NvAPI; адреса проверены на ноль.
        unsafe {
            use std::mem::transmute as cast;
            let initialize: unsafe extern "C" fn() -> i32 = cast(find(&[0x0150_E828])?);
            if initialize() != 0 {
                return None;
            }
            Some(Self {
                create: cast::<*const c_void, unsafe extern "C" fn(*mut Handle) -> i32>(find(&[0x0694_D52E])?),
                destroy: cast::<*const c_void, unsafe extern "C" fn(Handle) -> i32>(find(&[0xDAD9_CFF8])?),
                load: cast::<*const c_void, unsafe extern "C" fn(Handle) -> i32>(find(&[0x375D_BD6B])?),
                save: cast::<*const c_void, unsafe extern "C" fn(Handle) -> i32>(find(&[0xFCBC_7E14])?),
                base: cast::<*const c_void, unsafe extern "C" fn(Handle, *mut Handle) -> i32>(find(&[0xDA84_66A0])?),
                find: cast::<*const c_void, unsafe extern "C" fn(Handle, *const u16, *mut Handle) -> i32>(find(&[0x7E4A_9A0B])?),
                list: cast::<*const c_void, unsafe extern "C" fn(Handle, Handle, u32, *mut u32, *mut Setting) -> i32>(find(&[0xCFD6_983E, 0xAE30_39DA])?),
                set: cast::<*const c_void, unsafe extern "C" fn(Handle, Handle, *mut Setting, u32, u32) -> i32>(find(&[0x8A2C_F5F5, 0x577D_D202])?),
                reset: cast::<*const c_void, unsafe extern "C" fn(Handle, Handle, u32) -> i32>(find(&[0x7DD5_B261, 0x53F0_381E])?),
                delete: cast::<*const c_void, unsafe extern "C" fn(Handle, Handle, u32) -> i32>(find(&[0xD20D_29DF, 0xE4A2_6362])?),
            })
        }
    }
}

/// Копия базы драйвера в памяти. Закрытие без `save` ничего не меняет.
struct Session {
    api: Api,
    handle: Handle,
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: сеанс создан в `open` и закрывается один раз.
        unsafe { (self.api.destroy)(self.handle) };
    }
}

fn check(status: i32, what: &str) -> Res {
    if status == 0 { Ok(()) } else { Err(format!("Драйвер NVIDIA: {what} — ошибка {status}")) }
}

impl Session {
    fn open() -> Res<Self> {
        let api = Api::get().ok_or("Драйвер NVIDIA не отвечает")?;
        let mut handle: Handle = std::ptr::null_mut();
        // SAFETY: функция записывает описатель сеанса.
        check(unsafe { (api.create)(&mut handle) }, "сеанс")?;
        let s = Self { api, handle };
        // SAFETY: сеанс открыт.
        check(unsafe { (api.load)(s.handle) }, "чтение базы профилей")?;
        Ok(s)
    }

    /// `None` — такого профиля в драйвере нет.
    fn profile(&self, name: &str) -> Option<Handle> {
        let mut p: Handle = std::ptr::null_mut();
        let status = if name == BASE_PROFILE {
            // SAFETY: сеанс открыт, функция записывает описатель профиля.
            unsafe { (self.api.base)(self.handle, &mut p) }
        } else {
            let mut wide = [0u16; NAME];
            for (d, s) in wide.iter_mut().zip(name.encode_utf16().take(NAME - 1)) {
                *d = s;
            }
            // SAFETY: имя занимает буфер NvAPI_UnicodeString целиком и завершается нулём.
            unsafe { (self.api.find)(self.handle, wide.as_ptr(), &mut p) }
        };
        (status == 0 && !p.is_null()).then_some(p)
    }

    /// Параметры, заданные в профиле пользователем.
    fn read(&self, profile: Handle) -> Vec<(u32, DrsData)> {
        const CHUNK: usize = 64;
        let mut out = vec![];
        let mut start = 0u32;
        loop {
            let mut buf = vec![Setting::new(0); CHUNK];
            let mut count = CHUNK as u32;
            // SAFETY: буфер на CHUNK структур с заполненной версией, его размер передан.
            let status = unsafe { (self.api.list)(self.handle, profile, start, &mut count, buf.as_mut_ptr()) };
            if status != 0 || count == 0 {
                return out;
            }
            let found = &buf[..(count as usize).min(CHUNK)];
            out.extend(found.iter().filter(|s| s.current_predefined == 0 && s.location == 0).filter_map(|s| Some((s.id, s.value()?))));
            if (count as usize) < CHUNK {
                return out;
            }
            start += count;
        }
    }

    fn write(&self, profile: Handle, id: u32, value: Option<&DrsData>) -> Res {
        let status = match value {
            Some(v) => {
                let mut s = Box::new(Setting::with(id, v));
                // SAFETY: структура заполнена и живёт до конца вызова.
                unsafe { (self.api.set)(self.handle, profile, &mut *s, 0, 0) }
            }
            // SAFETY: профиль получен от этого же сеанса. Если у драйвера своего значения нет, параметр удаляется.
            None => unsafe {
                match (self.api.reset)(self.handle, profile, id) {
                    0 => 0,
                    _ => (self.api.delete)(self.handle, profile, id),
                }
            },
        };
        check(status, &format!("параметр 0x{id:08X}"))
    }

    fn state(&self, profiles: &[&str]) -> DrsState {
        let mut out = DrsState::default();
        for name in profiles {
            let Some(p) = self.profile(name) else { continue };
            out.present.insert((*name).into());
            out.values.extend(self.read(p).into_iter().map(|(id, v)| (((*name).to_string(), id), v)));
        }
        out
    }

    /// Меняет копию в памяти. Профили, которых в драйвере нет, пропускаются: возвращаются их имена.
    fn apply(&self, list: &[DrsValue]) -> Res<BTreeSet<String>> {
        let mut missing = BTreeSet::new();
        for v in list {
            match self.profile(&v.profile) {
                Some(p) => self.write(p, v.id, v.value.as_ref())?,
                None => {
                    missing.insert(v.profile.clone());
                }
            }
        }
        Ok(missing)
    }
}

// ----- Ядро -----

fn fake_key(profile: &str, id: u32) -> String {
    format!("drs:{profile}|{id:08X}")
}

/// Файлы базы профилей: две копии и номер действующей.
fn database() -> [PathBuf; 3] {
    let dir = PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into())).join(r"NVIDIA Corporation\Drs");
    ["nvdrsdb0.bin", "nvdrsdb1.bin", "nvdrssel.bin"].map(|f| dir.join(f))
}

/// Время изменения файлов базы: пока оно прежнее, профили не перечитываются.
fn stamp(profiles: &[&str]) -> String {
    let times = database().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).map(|t| format!("{t:?}")).unwrap_or_default());
    format!("{}|{}", profiles.join(","), times.join("|"))
}

impl Engine {
    /// Параметры, заданные пользователем в этих профилях. `None` — драйвер NVIDIA не отвечает.
    /// В режиме Test профили изображаются записями «drs:профиль|параметр» в `fakes`.
    pub fn nvidia_profiles(&self, profiles: &[&str]) -> Option<DrsState> {
        if self.mode == Mode::Test {
            if self.fakes.contains_key("drs:absent") {
                return None;
            }
            let values = self
                .fakes
                .iter()
                .filter_map(|(k, v)| {
                    let (p, id) = k.strip_prefix("drs:")?.rsplit_once('|')?;
                    Some(((p.to_string(), u32::from_str_radix(id, 16).ok()?), DrsData::decode(v)?))
                })
                .filter(|((p, _), _)| profiles.contains(&p.as_str()))
                .collect();
            return Some(DrsState { present: profiles.iter().map(|p| (*p).to_string()).collect(), values });
        }
        let stamp = stamp(profiles);
        if let Some((s, state)) = self.nvidia.borrow().as_ref()
            && *s == stamp
        {
            return Some(state.clone());
        }
        let state = Session::open().ok()?.state(profiles);
        *self.nvidia.borrow_mut() = Some((stamp, state.clone()));
        Some(state)
    }

    /// Пишет параметры одним сеансом и сохраняет базу драйвера. Уже совпавшие значения не трогаются.
    pub fn set_nvidia(&mut self, list: &[DrsValue]) -> Res {
        self.assert_writable("профиль драйвера NVIDIA")?;
        let mut names: Vec<&str> = list.iter().map(|v| v.profile.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let now = self.nvidia_profiles(&names).ok_or("Драйвер NVIDIA не отвечает")?;
        let changes: Vec<DrsValue> = list.iter().filter(|v| now.present.contains(&v.profile) && now.values.get(&v.key()) != v.value.as_ref()).cloned().collect();
        if changes.is_empty() {
            return Ok(());
        }
        if self.mode == Mode::Test {
            for v in &changes {
                let key = fake_key(&v.profile, v.id);
                match &v.value {
                    Some(d) => self.fakes.insert(key, d.encode()),
                    None => self.fakes.remove(&key),
                };
            }
            self.calls.push(format!("NVIDIA параметров {}", changes.len()));
            return Ok(());
        }
        self.checkpoint()?;
        let session = Session::open()?;
        session.apply(&changes)?;
        // SAFETY: сеанс открыт; функция записывает базу профилей драйвера.
        check(unsafe { (session.api.save)(session.handle) }, "сохранение базы профилей")?;
        drop(session);
        *self.nvidia.borrow_mut() = None;
        // Драйвер оставляет базу в кэше Windows. После внезапной перезагрузки он взял бы прежнюю копию
        for file in database() {
            if let Err(e) = std::fs::OpenOptions::new().write(true).open(&file).and_then(|f| f.sync_all()) {
                self.log(Level::Warn, format!("База профилей NVIDIA не записана на диск сразу: {} — {e}", file.display()));
            }
        }
        // Успешный ответ драйвера ещё не означает, что значение в базе: база читается заново
        let saved = self.nvidia_profiles(&names).ok_or("Драйвер NVIDIA не отвечает")?;
        let lost = changes.iter().filter(|v| saved.values.get(&v.key()) != v.value.as_ref()).count();
        if lost > 0 {
            return Err(format!("Драйвер NVIDIA не сохранил параметров: {lost} из {}", changes.len()));
        }
        for v in &changes {
            let shown = v.value.as_ref().map_or_else(|| "значение драйвера".into(), DrsData::encode);
            self.log(Level::Change, format!("NVIDIA {} 0x{:08X} = {shown}", v.profile, v.id));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_survive_the_driver_structure_and_the_backup() {
        for v in [DrsData::Dword(0xFFFF_FFFF), DrsData::Binary(vec![0, 0, 0, 0x40, 0, 0, 0, 0]), DrsData::Binary(vec![1, 2, 3]), DrsData::Text("Профиль".into())] {
            assert_eq!(Setting::with(7, &v).value().as_ref(), Some(&v));
            let x = DrsValue::new(BASE_PROFILE, 7, Some(v));
            assert_eq!(DrsValue::from_json(&x.to_json()).as_ref(), Some(&x));
        }
        let none = DrsValue::new("Игра", 0x10E3_0043, None);
        assert_eq!(DrsValue::from_json(&none.to_json()), Some(none));
    }

    /// Настоящий драйвер: параметры пишутся в сеанс и читаются обратно. База не сохраняется, поэтому
    /// настройки компьютера остаются прежними.
    #[test]
    #[ignore = "обращается к драйверу NVIDIA, ничего не сохраняет"]
    fn driver_accepts_values_in_a_session_that_is_not_saved() {
        let Ok(s) = Session::open() else { return println!("драйвера NVIDIA нет") };
        let base = s.profile(BASE_PROFILE).unwrap();
        let before = s.read(base);
        println!("задано параметров в базовом профиле: {}", before.len());
        // Число, данные и строка; значения заведомо отличаются от текущих
        let probe = [(0x1057_EB71, DrsData::Dword(1)), (0x1083_5000, DrsData::Dword(1)), (0x000F_00FF, DrsData::Binary(vec![9, 0, 0, 0, 0, 0, 0, 0]))];
        for (id, v) in &probe {
            s.write(base, *id, Some(v)).unwrap();
        }
        let now: BTreeMap<u32, DrsData> = s.read(base).into_iter().collect();
        for (id, v) in &probe {
            assert_eq!(now.get(id), Some(v), "0x{id:08X}");
        }
        for (id, _) in &probe {
            s.write(base, *id, None).unwrap();
        }
        let now: BTreeMap<u32, DrsData> = s.read(base).into_iter().collect();
        assert!(probe.iter().all(|(id, _)| !now.contains_key(id)), "сброс убирает значение пользователя");
        drop(s);
        assert_eq!(Session::open().unwrap().read(Session::open().unwrap().profile(BASE_PROFILE).unwrap()).len(), before.len());
    }

    /// Каждый параметр, заданный в драйвере этого компьютера, действительно сбрасывается, в том числе
    /// текстовый и скрытый. База не сохраняется.
    #[test]
    #[ignore = "обращается к драйверу NVIDIA, ничего не сохраняет"]
    fn every_setting_of_this_driver_can_be_removed() {
        let Ok(s) = Session::open() else { return println!("драйвера NVIDIA нет") };
        let base = s.profile(BASE_PROFILE).unwrap();
        for (id, _) in s.read(base) {
            s.write(base, id, None).unwrap();
            assert!(s.read(base).iter().all(|(i, _)| *i != id), "0x{id:08X} остался");
        }
    }
}
