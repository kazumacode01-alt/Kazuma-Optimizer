//! Раздел «Питание и устройства».

use super::*;
use crate::engine::RegData;
use crate::engine::power::{self, BALANCED, HIGH_PERFORMANCE, POWER_SAVER, PowerValue, ULTIMATE};
use serde_json::{Value, json};

const MM: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const FS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem";
const POWER_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Power";
const PLAN_NAME: &str = "CS2_Optimized";
const BALANCED_NAME: &str = "Сбалансированная (Оптимизированная)";

const fn v(sub: &'static str, setting: &'static str, ac: u32, dc: u32) -> PowerValue {
    PowerValue { sub, setting, ac, dc }
}

const SUB_NONE: &str = "fea3413e-7e05-4911-9a71-700331f1c294";
const SUB_DISK: &str = "0012ee47-9041-4b5d-9b77-535fba8b1442";
const SUB_SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
const SUB_USB: &str = "2a737441-1930-4402-8d77-b2bebba308a3";
const SUB_IDLE: &str = "2e601130-5351-4d9d-8e04-252966bad054";
const SUB_INTSTEER: &str = "48672f38-7a9a-4bb2-8bf8-3d85be19de4e";
const SUB_PCIE: &str = "501a4d13-42af-4429-9fd1-a8218c268e20";
const SUB_DISPLAY: &str = "7516b95f-f776-4464-8c53-06167f40cc99";
const SUB_PRESENCE: &str = "8619b916-e004-4dd8-9b66-dae86f806698";
const SUB_MEDIA: &str = "9596fb26-9850-41fd-ac3e-f7c3c00afd4b";
const SUB_SAVER: &str = "de830923-a562-41af-a086-e3a2c6bad2da";

/// Параметры процессора для CS2_Optimized (одинаковые от сети и от батареи).
const CPU: [(&str, u32); 86] = [
    ("06cadf0e-64ed-448a-8927-ce7bf90eb35d", 1), ("06cadf0e-64ed-448a-8927-ce7bf90eb35e", 1), ("0cc5b647-c1df-4637-891a-dec35c318583", 100),
    ("0cc5b647-c1df-4637-891a-dec35c318584", 100), ("12a0ab44-fe28-4fa9-b3bd-4b64f44960a6", 0), ("12a0ab44-fe28-4fa9-b3bd-4b64f44960a7", 0),
    ("1a98ad09-af22-42ca-8e61-f0a5802c270a", 0), ("1facfc65-a930-4bc5-9f38-504ec097bbc0", 100), ("2430ab6f-a520-44a2-9601-f7f23b5134b1", 100),
    ("2ddd5a84-5a71-437e-912a-db0b8c788732", 1), ("36687f9e-e3a5-4dbf-b1dc-15eb381c6863", 0), ("36687f9e-e3a5-4dbf-b1dc-15eb381c6864", 0),
    ("3b04d4fd-1cc7-4f23-ab1c-d1337819c4bb", 0), ("4009efa7-e72d-4cba-9edf-91084ea8cbc3", 1), ("40fbefc7-2e9d-4d25-a185-0cfd8574bac6", 2),
    ("40fbefc7-2e9d-4d25-a185-0cfd8574bac7", 2), ("43f278bc-0f8a-46d0-8b31-9a23e615d713", 0), ("447235c7-6a8d-4cc0-8e24-9eaf70b96e2b", 2),
    ("447235c7-6a8d-4cc0-8e24-9eaf70b96e2c", 2), ("45bcc044-d885-43e2-8605-ee0ec6e96b59", 100), ("465e1f50-b610-473a-ab58-00d1077dc418", 2),
    ("465e1f50-b610-473a-ab58-00d1077dc419", 2), ("4b70f900-cdd9-4e66-aa26-ae8417f98173", 100), ("4b70f900-cdd9-4e66-aa26-ae8417f98174", 100),
    ("4b92d758-5a24-4851-a470-815d78aee119", 1), ("4b92d758-5a24-4851-a470-815d78aee11a", 1), ("4bdaf4e9-d103-46d7-a5f0-6280121616ef", 0),
    ("4d2b0152-7d5c-498b-88e2-34345392a2c5", 5000), ("4e4450b3-6179-4e91-b8f1-5bb9938f81a1", 0), ("53824d46-87bd-4739-aa1b-aa793fac36d6", 0),
    ("5d76a2ca-e8c0-402f-a133-2158492d58ad", 0), ("603fe9ce-8d01-4b48-a968-1d706c28fd5c", 100), ("603fe9ce-8d01-4b48-a968-1d706c28fd5d", 100),
    ("60fbe21b-efd9-49f2-b066-8674d8e9f423", 0), ("616cdaa5-695e-4545-97ad-97dc2d1bdd88", 100), ("616cdaa5-695e-4545-97ad-97dc2d1bdd89", 100),
    ("619b7505-003b-4e82-b7a6-4dd29c300971", 100), ("619b7505-003b-4e82-b7a6-4dd29c300972", 100), ("64fcee6b-5b1f-45a4-a76a-19b2c36ee290", 1),
    ("6788488b-1b90-4d11-8fa7-973e470dff47", 100), ("69439b22-221b-4830-bd34-f7bcece24583", 100), ("6c2993b0-8f48-481f-bcc6-00dd2742aa06", 0),
    ("6ff13aeb-7897-4356-9999-dd9930af065f", 1), ("71021b41-c749-4d21-be74-a00f335d582b", 1), ("75b0ae3f-bce0-45a7-8c89-c9611c25e100", 0),
    ("75b0ae3f-bce0-45a7-8c89-c9611c25e101", 0), ("7b224883-b3cc-4d79-819f-8374152cbe7c", 0), ("7d24baa7-0b84-480f-840c-1b0743c00f5f", 1),
    ("7d24baa7-0b84-480f-840c-1b0743c00f60", 1), ("7f2492b6-60b1-45e5-ae55-773f8cd5caec", 1), ("7f2f5cfa-f10c-4823-b5e1-e93ae85f46b5", 0),
    ("828423eb-8662-4344-90f7-52bf15870f5a", 0), ("893dee8e-2bef-41e0-89c6-b55d0929964c", 100), ("893dee8e-2bef-41e0-89c6-b55d0929964d", 100),
    ("8baa4a8a-14c6-4451-8e8b-14bdbd197537", 0), ("93b8b6dc-0698-4d1c-9ee4-0644e900c85d", 5), ("943c8cb6-6f93-4227-ad87-e9a3feec08d1", 5),
    ("94d3a615-a899-4ac5-ae2b-e4d8f634367f", 1), ("97cfac41-2217-47eb-992d-618b1977c907", 0), ("984cf492-3bed-4488-a8f9-4286c97bf5aa", 1),
    ("984cf492-3bed-4488-a8f9-4286c97bf5ab", 1), ("9943e905-9a30-4ec1-9b99-44dd3b76f7a2", 0), ("b000397d-9b0b-483d-98c9-692a6060cfbf", 255),
    ("b000397d-9b0b-483d-98c9-692a6060cfc0", 255), ("b0deaf6b-59c0-4523-8a45-ca7f40244114", 1), ("b28a6829-c5f7-444e-8f61-10e24e85c532", 0),
    ("b669a5e9-7b1d-4132-baaa-49190abcfeb6", 1), ("bae08b81-2d5e-4688-ad6a-13243356654b", 5), ("bc5038f7-23e0-4960-96da-33abaf5935ec", 100),
    ("bc5038f7-23e0-4960-96da-33abaf5935ed", 100), ("be337238-0d82-4146-a960-4f3749d470c7", 2), ("bf903d33-9d24-49d3-a468-e65e0325046a", 0),
    ("c4581c31-89ab-4597-8e2b-9c9cab440e6b", 200000), ("c7be0679-2817-4d69-9d02-519a537ed0c6", 2), ("cfeda3d0-7697-4566-a922-a9086cd49dfa", 0),
    ("d8edeb9b-95cf-4f95-a73c-b061973693c8", 1), ("d8edeb9b-95cf-4f95-a73c-b061973693c9", 1), ("d92998c2-6a48-49ca-85d4-8cceec294570", 0),
    ("dfd10d17-d5eb-45dd-877a-9a34ddd15c82", 1), ("e0007330-f589-42ed-a401-5ddb10e785d3", 0), ("ea062031-0e34-4ff1-9b6d-eb1059334028", 100),
    ("ea062031-0e34-4ff1-9b6d-eb1059334029", 100), ("f735a673-2066-4f80-a0c5-ddee0cf1bf5d", 100), ("f8861c27-95e7-475c-865b-13c0cb3f9d6b", 255),
    ("f8861c27-95e7-475c-865b-13c0cb3f9d6c", 255), ("fddc842b-8364-4edc-94cf-c17f60de1c80", 100),
];

/// Значения схемы. Батарею (e73a048d) и кнопки с крышкой (4f971e89) не трогаем: это проверяет тест.
pub fn plan_values(performance: bool) -> Vec<PowerValue> {
    let mut l = vec![];
    let all0 = |l: &mut Vec<PowerValue>, sub: &'static str, ids: &[&'static str]| l.extend(ids.iter().map(|s| v(sub, s, 0, 0)));
    // Общие для обеих схем: таймер JavaScript, слайд-шоу фона, маршрутизация прерываний зафиксирована
    l.push(v("02f815b5-a5cf-4c84-bf20-649d1f75d3d8", "4c793e7d-a264-42e1-87d3-7a0d2f523ccd", 1, 1));
    l.push(v("0d7dbae2-4294-402a-ba8e-26777e8488cd", "309dce9b-bef4-4119-9921-a851fb12f0f4", 1, 1));
    l.push(v(SUB_INTSTEER, "2bfc24f9-5ea2-4801-8213-3dbae01aa39d", 4, 4));
    all0(&mut l, SUB_INTSTEER, &["73cde64d-d720-4bb2-a860-c755afe77ef2", "d6ba4903-386f-4c2c-8adb-5c21b3328d25"]);
    if !performance {
        l.push(v(SUB_DISK, "6738e2c4-e8a5-4a42-b16a-e040e769756e", 0, 1200));
        l.push(v("19cbb8fa-5279-450e-9fac-8a3d5fedd0c1", "12bbebe6-58d6-4636-95bb-3217ef867c1a", 0, 1));
        l.push(v(SUB_USB, "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", 0, 1));
        l.push(v(SUB_PCIE, "ee12f906-d277-404b-b6da-e5fa1a576df5", 0, 1));
        l.push(v(power::SUB_PROCESSOR, "893dee8e-2bef-41e0-89c6-b55d0929964c", 5, 5));
        l.push(v(power::SUB_PROCESSOR, "bc5038f7-23e0-4960-96da-33abaf5935ec", 100, 100));
        l.push(v(SUB_DISPLAY, "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e", 600, 300));
        return l;
    }
    // Пароль при пробуждении, тип схемы, простой устройств, ожидание с отключением, сеть в ожидании
    for (s, a) in [("0e796bdb-100d-47d6-a2d5-f7d2daa51f51", 0), ("245d8541-3943-4422-b025-13a784f679b7", 1), ("4faab71a-92e5-4726-b531-224559672d19", 0), ("68afb2d9-ee95-47a8-8f50-4115088073b1", 0), ("f15576e8-98b7-4186-b944-eafa664402d9", 1)] {
        l.push(v(SUB_NONE, s, a, a));
    }
    // Диск и NVMe: без HIPM/DIPM и APST, не отключать, максимум мощности
    all0(&mut l, SUB_DISK, &["0b2d69d7-a2a1-449c-9680-f91c70521c60", "6738e2c4-e8a5-4a42-b16a-e040e769756e", "80e3c60e-bb94-4ad8-bbe0-0d3195efc663", "d3d55efd-c1ff-424e-9dc3-441be7833010", "d639518a-e56d-4345-8af2-b9f32fb26109", "dab60367-53fe-4fbc-825e-521d069d2456", "dbc9e238-6de9-49e3-92cd-8c2b4946b472", "fc7372b6-ab2d-43ee-8797-15e9841f2cca", "fc95af4d-40e7-4b6d-835a-56d131dbc80e"]);
    l.push(v(SUB_DISK, "51dea550-bb38-4bc4-991b-eacf37be5ec8", 100, 100));
    l.push(v("19cbb8fa-5279-450e-9fac-8a3d5fedd0c1", "12bbebe6-58d6-4636-95bb-3217ef867c1a", 0, 0));
    // Сон: без автоматического сна и таймеров пробуждения; ждущий режим от батареи остаётся
    l.extend([v(SUB_SLEEP, "1a34bdc3-7e6b-442e-a9d0-64b6ef378e84", 1, 0), v(SUB_SLEEP, "25dfa149-5dd1-4736-b5ab-e8a37b5b8187", 0, 0), v(SUB_SLEEP, "29f6c1db-86da-48c5-9fdb-f2b67b1f44da", 600, 240)]);
    all0(&mut l, SUB_SLEEP, &["7bc4a2f9-d8fc-4469-b07b-33eb785aaca0", "94ac6d29-73ce-41a6-809f-6363ba21b47e", "9d7815a6-7ee4-497e-8888-515a05f02364", "bd3b718a-0680-4d9d-8ab2-e1d2b4ac806d", "d4c1d4c8-d5cc-43d3-b83e-fc51215cb04d"]);
    l.extend([v(SUB_SLEEP, "abfc2519-3608-4c2a-94ea-171b0ed546ab", 0, 1), v(SUB_SLEEP, "a4b195f5-8225-47d8-8012-9d41369786e2", 1, 1)]);
    // USB: без приостановки хабов и портов, без LPM, IOC на всех TD
    all0(&mut l, SUB_USB, &["0853a681-27c8-4100-a2fd-82013e970683", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", "d4e98f31-5ffe-4ce1-be31-1b38b384c009"]);
    l.push(v(SUB_USB, "498c044a-201b-4631-a522-5c744ed4e678", 1, 1));
    // Устойчивость простоя; объединение ввода-вывода выключено (в 2.0.0 здесь по ошибке было 50 мс)
    all0(&mut l, SUB_IDLE, &["3166bc41-7e98-4e03-b34e-ec0f5f2b218e", "c42b79aa-aa3a-484b-a98f-2cf32aa90a28", "d502f7ee-1dc7-4efd-a55d-f04b6f5c0545", "c36f0eb4-2988-4a70-8eee-0884fc2c2433"]);
    l.push(v(SUB_PCIE, "ee12f906-d277-404b-b6da-e5fa1a576df5", 0, 0));
    l.extend(CPU.iter().map(|(s, x)| v(power::SUB_PROCESSOR, s, *x, *x)));
    all0(&mut l, SUB_DISPLAY, &["17aaa29b-8b43-4b94-aafe-35f64daaf1ee", "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e", "8ec4b3a5-6868-48c2-be75-4f3044be88a7", "90959d22-d6a1-49b9-af93-bce885ad335b", "fbd9aa66-9553-4097-ba44-ed6e9d65eab8"]);
    l.extend([v(SUB_DISPLAY, "684c3e69-a4f7-4014-8754-d45179a56167", 1, 1), v(SUB_DISPLAY, "a9ceb8da-cd46-44fb-a98b-02af69de4623", 1, 1), v(SUB_DISPLAY, "aded5e82-b909-4619-9949-f5d71dac0bcb", 100, 100), v(SUB_DISPLAY, "f1fbfde2-a960-4165-9f88-50667911ce96", 100, 100)]);
    all0(&mut l, SUB_PRESENCE, &["0a7d6ab6-ac83-4ad1-8282-eca5b58308f3", "468fe7e5-1158-46ec-88bc-5b96c9e44fd0", "49cb11a5-56e2-4afb-9d38-3df47872e21b", "5adbbfbc-074e-4da1-ba38-db8b36b2c8f3", "60c07fe1-0556-45cf-9903-d56e32210242", "61f45dfe-1919-4180-bb46-8cc70e0b38f1", "82011705-fb95-4d46-8d35-4042b1d20def", "9fe527be-1b70-48da-930d-7bcf17b44990", "a79c8e0e-f271-482d-8f8a-5db9a18312de", "aca8648e-c4b1-4baa-8cce-9390ad647f8c", "c763ee92-71e8-4127-84eb-f6ed043a3e3d", "cf8c6097-12b8-4279-bbdd-44601ee5209d", "ee16691e-6ab3-4619-bb48-1c77c9357e5a"]);
    l.extend([v(SUB_MEDIA, "03680956-93bc-4294-bba6-4e0f09bb717f", 1, 1), v(SUB_MEDIA, "10778347-1370-4ee0-8bbd-33bdacaade49", 1, 1), v(SUB_MEDIA, "34c7b99f-9a6d-4b3c-8dc7-b6693b78cef4", 0, 0)]);
    // Ползунок питания AMD (есть только с драйвером чипсета AMD)
    l.push(v("c763b4ec-0e50-4b6b-9bed-2b92a6ee884e", "7ec1751b-60ed-4588-afb5-9819d3d77d90", 3, 3));
    all0(&mut l, SUB_SAVER, &["13d09884-f74e-474a-a852-b6bde8ad03a8", "5c5bb349-ad29-4ee2-9d0b-2b25270f7a81", "e69653ca-cf7f-4f05-aa73-cb833fa90ad4"]);
    l.push(v("e276e160-7cb0-43c6-b20b-73f5dce39954", "a1662ab2-9d34-4e53-ba8b-2639b9e20857", 2, 1));
    l.push(v("f693fb01-e858-4f00-b20f-f30e12ac06d6", "191f65b5-d45c-4a4f-8aae-1ab8bfd980e6", 1, 1));
    l
}

/// Порт PowerPlan.ps1: стандартные схемы → своя схема на GUID «Высокой производительности» → очистка старых.
fn power_plan(e: &mut Engine, mode: &str) -> Res {
    if let Some((id, _)) = e.active_scheme() {
        e.set_data("ActiveScheme", json!(id));
    }
    e.power_restore_defaults()?;
    if mode == "restore" {
        return e.power_activate(BALANCED);
    }
    // На ноутбуках с Modern Standby «Высокой производительности» нет — создаём её копией Сбалансированной
    if !e.power_schemes().iter().any(|s| s == HIGH_PERFORMANCE) {
        e.power_duplicate(BALANCED, HIGH_PERFORMANCE)?;
    }
    let performance = mode == "perf";
    let scheme = if performance { HIGH_PERFORMANCE } else { BALANCED };
    if performance {
        e.power_rename(scheme, PLAN_NAME, "Максимальная производительность")?;
    } else {
        e.power_rename(scheme, BALANCED_NAME, "Сбалансированный режим с мягкими оптимизациями для снижения задержек и нагрева")?;
    }
    e.power_set(scheme, &plan_values(performance))?;
    e.power_activate(scheme)?;
    for old in e.power_schemes() {
        if old != scheme && ![BALANCED, HIGH_PERFORMANCE, POWER_SAVER, ULTIMATE].contains(&old.as_str()) {
            e.power_delete(&old)?;
        }
    }
    Ok(())
}

fn plan_status(e: &Engine, _: &Sys) -> Status {
    let Some((id, name)) = e.active_scheme() else { return Status::new(State::Default, "по умолчанию").with("restore") };
    match () {
        () if name == PLAN_NAME => Status::new(State::Applied, PLAN_NAME).with("perf"),
        () if name.contains("Оптимизированная") => Status::new(State::Applied, "сбаланс. (опт.)").with("balanced"),
        () if [BALANCED, HIGH_PERFORMANCE, POWER_SAVER, ULTIMATE].contains(&id.as_str()) => Status::new(State::Default, name).with("restore"),
        () => Status::new(State::Default, name),
    }
}

// ----- Энергосбережение устройств -----

const USB_VALUES: [&str; 4] = ["EnhancedPowerManagementEnabled", "SelectiveSuspendEnabled", "EnableSelectiveSuspend", "AllowIdleIrpInD3"];

fn devices_off(e: &mut Engine) -> Res {
    let out = e.powershell(
        "Энергосбережение устройств (MSPower_DeviceEnable)",
        "Get-CimInstance -Namespace root\\wmi -ClassName MSPower_DeviceEnable -ErrorAction SilentlyContinue | \
         Where-Object { $_.Enable } | ForEach-Object { try { $_.Enable = $false; Set-CimInstance -InputObject $_ -ErrorAction Stop; $_.InstanceName } catch { } }",
    )?;
    let names: Vec<Value> = out.text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| json!(l)).collect();
    e.set_data("Devices", Value::Array(names));
    for root in ["USB", "USBSTOR", "BTHUSB"] {
        let rp = format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{root}");
        for dev in e.subkeys(&rp) {
            for inst in e.subkeys(&format!(r"{rp}\{dev}")) {
                let dp = format!(r"{rp}\{dev}\{inst}\Device Parameters");
                if !e.key_exists(&dp) {
                    continue;
                }
                for name in USB_VALUES {
                    util::try_set(e, &dp, name, 0);
                }
            }
        }
    }
    Ok(())
}

fn devices_back(e: &mut Engine, rec: &Record) -> Res {
    let list: Vec<String> = rec.data.get("Devices").map(crate::engine::state::as_list).unwrap_or_default().iter().filter_map(|v| v.as_str().map(String::from)).collect();
    if list.is_empty() {
        return Ok(());
    }
    let script = format!(
        "$l = @({}); Get-CimInstance -Namespace root\\wmi -ClassName MSPower_DeviceEnable -ErrorAction SilentlyContinue | \
         Where-Object {{ $l -contains $_.InstanceName -and -not $_.Enable }} | ForEach-Object {{ try {{ $_.Enable = $true; Set-CimInstance -InputObject $_ -ErrorAction Stop }} catch {{ }} }}",
        util::ps_list(&list)
    );
    e.powershell("Возврат энергосбережения устройств", &script).map(drop)
}

// ----- Файл подкачки -----

fn pagefile(key: &'static str, label: &'static str, short: &'static str, value: Vec<String>) -> Choice {
    ch(key, label, short).with(vec![reg(MM, "PagingFiles", RegData::MultiSz(value))])
}

fn pagefile_status(e: &Engine, _: &Sys) -> Status {
    let items = match e.reg(MM, "PagingFiles") {
        Some(RegData::MultiSz(l)) => l,
        Some(RegData::Sz(s)) => vec![s],
        _ => vec![],
    };
    let Some(first) = items.iter().find(|s| !s.is_empty()) else { return Status::new(State::Applied, "выключен").with("none") };
    if first.starts_with("?:") {
        return Status::new(State::Default, "авто").with("auto");
    }
    let nums: Vec<u32> = first.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    match nums[..] {
        [a, b] if a == b && a > 0 => {
            let st = Status::new(State::Applied, format!("фикс. {} ГБ", (a as f32 / 1024.0 * 10.0).round() / 10.0));
            match a {
                8192 => st.with("f8"),
                16384 => st.with("f16"),
                _ => st,
            }
        }
        _ => Status::new(State::Default, "по выбору системы"),
    }
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

// ----- Сжатие памяти -----

fn memcomp_status(e: &Engine, s: &Sys) -> Status {
    match s.probe.as_ref().and_then(|p| p.memory_compression) {
        Some(true) => Status::new(State::Default, "включено"),
        Some(false) => Status::new(State::Applied, "выключено"),
        None => Status::by_record(e, "sys.memcomp", "выключено"),
    }
}

pub fn tweaks() -> Vec<Tweak> {
    let t = |id, title| Tweak::new(Section::System, id, title);
    vec![
        Tweak {
            summary: "Процессор всегда на полной частоте, без парковки ядер",
            details: "CS2_Optimized: процессор всегда на максимальной частоте, парковка ядер и программные политики \
                      производительности выключены, без энергосбережения PCIe, USB, диска и видеокарты, маршрутизация \
                      прерываний зафиксирована. Простой процессора (C-states) не отключается — как у автора LLC: \
                      выигрыш в наносекунды не стоит +5 °C. Батарея, кнопки питания и крышка не трогаются. На ноутбуке \
                      от батареи выбирайте «Сбалансированная (оптимизированная)».",
            impact: Impact::High,
            choices: vec![
                ch("perf", "CS2_Optimized — максимальная производительность", PLAN_NAME).rec(),
                ch("balanced", "Сбалансированная (оптимизированная) — для ноутбука от батареи", "сбаланс. (опт.)"),
                ch("restore", "Стандартные схемы Windows", "стандартная"),
            ],
            default_choice: Some("restore"),
            apply: Some(|e, _, c| power_plan(e, c.unwrap_or("perf"))),
            revert: Some(|e, _, rec| {
                e.power_restore_defaults()?;
                let saved = rec.data.get("ActiveScheme").and_then(Value::as_str).map(String::from);
                let id = saved.filter(|g| e.power_schemes().contains(g)).unwrap_or_else(|| BALANCED.into());
                e.power_activate(&id)
            }),
            revert_default: Some(|e, _| power_plan(e, "restore")),
            status: Some(plan_status),
            ..t("power.plan", "Схема электропитания")
        },
        Tweak {
            summary: "Мышь, клавиатура, звук и сеть не засыпают",
            details: "Снимает «Разрешить отключение этого устройства для экономии энергии» у всех устройств и \
                      отключает выборочную приостановку USB- и Bluetooth-устройств. Устройства не тратят время на \
                      пробуждение. Пробуждение ПК мышью и клавиатурой не меняется. На ноутбуке от батареи время работы \
                      немного сократится.",
            impact: Impact::Medium,
            reboot: true,
            apply: Some(|e, _, _| devices_off(e)),
            revert: Some(|e, _, rec| devices_back(e, rec)),
            status: Some(|e, _| Status::by_record(e, "power.devices", "применено")),
            ..t("power.devices", "Без энергосбережения устройств и USB")
        },
        Tweak {
            summary: "Discord, OBS и игра после Alt+Tab не уходят на слабые ядра",
            details: "Power Throttling (EcoQoS) переводит «фоновые» процессы на энергоэффективные ядра и низкие частоты. \
                      Под это попадают Discord, OBS, браузер с трансляцией и сама игра на секунды после Alt+Tab. Твик \
                      выключает его и постоянную оценку энергопотребления процессов. Сильнее всего заметно на Intel с \
                      E-ядрами и на ноутбуках.",
            reboot: true,
            entries: vec![
                reg(format!(r"{POWER_KEY}\PowerThrottling"), "PowerThrottlingOff", 1),
                reg(POWER_KEY, "EnergyEstimationEnabled", 0).or(1),
            ],
            ..t("power.throttling", "Без Power Throttling (EcoQoS)")
        },
        Tweak {
            summary: "Каждое включение — чистый старт, минус несколько ГБ на диске",
            details: "Быстрый запуск — это гибернация ядра: при «выключении» драйверы и таймеры не перезапускаются, \
                      и система неделями работает без настоящей перезагрузки. Без него каждое включение — чистый старт. \
                      Заодно удаляется hiberfil.sys. Сон продолжает работать.",
            reboot: true,
            entries: vec![reg(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 0).or(1)],
            apply: Some(|e, _, _| {
                e.set_data("Hibernate", json!(e.reg_u32(POWER_KEY, "HibernateEnabled").unwrap_or(1)));
                e.exec("powercfg", &["/hibernate", "off"]).map(drop)
            }),
            revert: Some(|e, _, rec| match rec.data.get("Hibernate").and_then(Value::as_u64) {
                Some(1) | None => e.exec("powercfg", &["/hibernate", "on"]).map(drop),
                _ => Ok(()),
            }),
            revert_default: Some(|e, _| e.exec("powercfg", &["/hibernate", "on"]).map(drop)),
            ..t("power.hibernate", "Без быстрого запуска и гибернации")
        },
        Tweak {
            kind: Kind::Page(Tool::Devices),
            impact: Impact::High,
            reboot: true,
            summary: "Прерывания мыши, видеокарты и сети — на разных ядрах, MSI вкл",
            details: "По словам автора LLC — важнейший твик. Прерывания USB-контроллеров, видеокарты и сетевой карты \
                      привязываются к разным ядрам, а не к нулевому, и устройства переводятся в режим MSI. Меньше \
                      очередей ISR/DPC на одном ядре, стабильнее время кадра. Все изменения сохраняются и \
                      возвращаются кнопкой «Вернуть как было».",
            ..t("tool.devicetweaker", "Прерывания устройств и MSI")
        },
        Tweak {
            kind: Kind::Page(Tool::Interrupts),
            summary: "Сколько времени каждое ядро тратит на драйверы",
            details: "Показывает долю времени ISR и DPC на каждом ядре и текущее разрешение системного таймера. Видно, \
                      разъехались ли прерывания по ядрам и не держит ли какая-то программа таймер 0,5 мс. Замер — \
                      10 секунд в простое или 20 секунд в игре. Ничего не меняет.",
            ..t("tool.interrupts", "Замер прерываний и DPC по ядрам")
        },
        Tweak {
            summary: "Процессор не тратит время на «Сжатую память»",
            details: "При 16 ГБ памяти и больше сжатие страниц только тратит процессорное время. После отключения при \
                      нехватке памяти Windows сразу использует файл подкачки. «Чистильщики памяти» (ISLC, MemReduct) \
                      не нужны — они вызывают статтеры.",
            needs: &[Need::Ram16],
            reboot: true,
            apply: Some(|e, s, _| {
                let was = s.probe.as_ref().and_then(|p| p.memory_compression).unwrap_or(true);
                e.set_data("WasEnabled", json!(was));
                e.powershell("Disable-MMAgent -MemoryCompression", "Disable-MMAgent -MemoryCompression -ErrorAction Stop").map(drop)
            }),
            revert: Some(|e, _, rec| match rec.data.get("WasEnabled").and_then(Value::as_bool) {
                Some(false) => Ok(()),
                _ => e.powershell("Enable-MMAgent -MemoryCompression", "Enable-MMAgent -MemoryCompression -ErrorAction SilentlyContinue").map(drop),
            }),
            revert_default: Some(|e, _| e.powershell("Enable-MMAgent -MemoryCompression", "Enable-MMAgent -MemoryCompression -ErrorAction SilentlyContinue").map(drop)),
            status: Some(memcomp_status),
            ..t("sys.memcomp", "Отключить сжатие памяти")
        },
        Tweak {
            summary: "Ядро в памяти, без отметок доступа и коротких имён 8.3",
            details: "Ядро и драйверы не выгружаются в файл подкачки; NTFS не обновляет время последнего доступа при \
                      каждом чтении файла и не создаёт короткие имена 8.3. Эффект небольшой — меньше лишних записей \
                      на диск.",
            reboot: true,
            entries: vec![
                reg(MM, "DisablePagingExecutive", 1).or(0),
                reg(FS, "NtfsDisableLastAccessUpdate", 0x8000_0001).or(0x8000_0002),
                reg(FS, "NtfsDisable8dot3NameCreation", 1).or(2),
            ],
            ..t("sys.ntfs", "Память и NTFS без лишних записей")
        },
        Tweak {
            summary: "Файл подкачки не растёт посреди игры",
            details: "Фиксированный размер не даёт файлу подкачки расширяться во время игры. 8 ГБ — для 16 ГБ памяти \
                      и больше, 16 ГБ — для 8 ГБ. Полное отключение прироста не даёт: игра или браузер могут вылетать \
                      с «нехваткой памяти» даже при свободной ОЗУ, а дампы сбоев перестанут создаваться.",
            reboot: true,
            choices: {
                let drive = system_drive();
                vec![
                    pagefile("auto", "Автоматически, как в Windows", "авто", vec![r"?:\pagefile.sys".into()]),
                    pagefile("f8", "Фиксированный 8 ГБ на системном диске", "фикс. 8 ГБ", vec![format!(r"{drive}\pagefile.sys 8192 8192")]).rec(),
                    pagefile("f16", "Фиксированный 16 ГБ на системном диске", "фикс. 16 ГБ", vec![format!(r"{drive}\pagefile.sys 16384 16384")]),
                    pagefile("none", "Отключить (не рекомендуется)", "выключен", vec![]),
                ]
            },
            default_choice: Some("auto"),
            status: Some(pagefile_status),
            ..t("sys.pagefile", "Файл подкачки")
        },
        Tweak {
            summary: "Первые матчи после чистки диска без статтеров",
            details: "Очистка диска и «Контроль памяти» периодически удаляют кэш шейдеров DirectX. После этого CS2 \
                      заново компилирует шейдеры, и первые матчи идут со статтерами. Твик запрещает только \
                      автоматическую очистку этого кэша: вручную его по-прежнему можно удалить.",
            entries: vec![reg(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\VolumeCaches\D3D Shader Cache", "Autorun", 0).or(1)],
            ..t("sys.shadercache", "Не удалять кэш шейдеров")
        },
        Tweak {
            kind: Kind::Action,
            summary: "Доделать работу, которую Windows копит «на простой»",
            details: "После обновлений Windows, .NET и драйверов система неделю доделывает работу в простое: компилирует \
                      сборки .NET, выполняет обслуживание, оптимизирует диски. Простоем Windows считает и разминку, \
                      когда вы не трогаете мышь. Пункт делает всё сразу, пока вы рядом. Займёт от минуты до получаса — \
                      запускайте после обновлений, а не перед матчем.",
            choices: vec![ch("run", "Выполнить сейчас", "выполнить").rec()],
            apply: Some(|e, _, _| {
                let net = crate::engine::system_root().join("Microsoft.NET");
                for fw in ["Framework64", "Framework"] {
                    let ngen = net.join(fw).join(r"v4.0.30319\ngen.exe");
                    if ngen.is_file() {
                        e.log(Level::Info, format!(".NET ({fw}): компиляция отложенных сборок"));
                        e.run_program(&ngen, &["executeQueuedItems"])?;
                    }
                }
                e.log(Level::Info, "Задачи простоя Windows (выполняются в фоне ещё несколько минут)");
                e.exec("rundll32", &["advapi32.dll,ProcessIdleTasks"])?;
                e.log(Level::Info, "Оптимизация дисков: TRIM для SSD, дефрагментация HDD");
                e.exec("defrag", &["/C", "/O", "/H"]).map(drop)
            }),
            ..t("sys.idletasks", "Выполнить отложенные задачи сейчас")
        },
        Tweak {
            kind: Kind::Action,
            summary: "Отключить лишние устройства и монопольный режим",
            details: "Совет автора LLC: в окне «Звук» на вкладках «Воспроизведение» и «Запись» отключите устройства, \
                      которыми не пользуетесь (правый клик → Отключить), а в свойствах нужных на вкладке «Дополнительно» \
                      снимите обе галочки монопольного режима. Надёжно сделать это программой нельзя, поэтому \
                      откроется классическое окно «Звук».",
            choices: vec![ch("open", "Открыть окно «Звук»", "открыть").rec()],
            apply: Some(|e, _, _| e.open_item("control.exe", Some("mmsys.cpl,,0"))),
            ..t("tool.sound", "Звук: лишние устройства")
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Регрессия 2.0.0: в батарею и кнопки питания писались «ничего не делать».
    #[test]
    fn battery_and_buttons_are_untouched() {
        for perf in [true, false] {
            let values = plan_values(perf);
            assert!(values.iter().all(|x| x.sub != "e73a048d-bf27-4f12-9731-8b2076e8891f" && x.sub != "4f971e89-eebd-4455-a8de-9e59040e7347"));
            assert!(values.iter().all(|x| power::guid(x.sub).is_some() && power::guid(x.setting).is_some()));
            let io = values.iter().find(|x| x.setting == "c36f0eb4-2988-4a70-8eee-0884fc2c2433");
            assert!(io.is_none_or(|x| x.ac == 0), "объединение ввода-вывода должно быть выключено");
        }
        assert!(plan_values(true).len() > 150);
    }
}
