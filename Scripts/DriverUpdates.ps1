param(
    [ValidateSet("Disable", "Enable", "Status")]
    [string]$Action = "Status"
)

Set-ExecutionPolicy Bypass -Scope Process -Force

if (-NOT ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole] "Administrator")) {
    Write-Host "[!] Требуются права Администратора. Перезапуск..." -ForegroundColor Red
    Start-Process powershell.exe -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -Action $Action" -Verb RunAs
    exit
}

$ErrorActionPreference = "Continue"

function Write-Status   { param($msg) Write-Host "[*] $msg" -ForegroundColor Cyan }
function Write-Success  { param($msg) Write-Host "[+] $msg" -ForegroundColor Green }
function Write-ErrorMsg { param($msg) Write-Host "[-] $msg" -ForegroundColor Red }
function Write-Warn     { param($msg) Write-Host "[!] $msg" -ForegroundColor Yellow }

# ==============================================================================
# Win32 API для работы с привилегиями, реестром, DACL служб и TrustedInstaller
# ==============================================================================

function Enable-TokenPrivilege {
    param([string]$Privilege)
    if (-not ([System.Management.Automation.PSTypeName]'DRV.TokenPriv').Type) {
        Add-Type -Namespace DRV -Name TokenPriv -MemberDefinition @'
[DllImport("advapi32.dll", ExactSpelling=true, SetLastError=true)]
public static extern bool AdjustTokenPrivileges(
    IntPtr htok, bool disAll, ref TokPriv1Luid newState, int len, IntPtr prev, IntPtr relen);
[DllImport("advapi32.dll", ExactSpelling=true, SetLastError=true)]
public static extern bool OpenProcessToken(IntPtr h, int acc, ref IntPtr phtok);
[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool LookupPrivilegeValue(string host, string name, ref long pluid);
[StructLayout(LayoutKind.Sequential, Pack=1)]
public struct TokPriv1Luid { public int Count; public long Luid; public int Attr; }
public const int SE_PRIVILEGE_ENABLED = 0x00000002;
public const int TOKEN_QUERY          = 0x00000008;
public const int TOKEN_ADJUST_PRIVS   = 0x00000020;
public static bool Enable(long processHandle, string privilege) {
    TokPriv1Luid tp; IntPtr htok = IntPtr.Zero;
    bool ok = OpenProcessToken(new IntPtr(processHandle), TOKEN_ADJUST_PRIVS | TOKEN_QUERY, ref htok);
    tp.Count = 1; tp.Luid = 0; tp.Attr = SE_PRIVILEGE_ENABLED;
    ok = LookupPrivilegeValue(null, privilege, ref tp.Luid);
    ok = AdjustTokenPrivileges(htok, false, ref tp, 0, IntPtr.Zero, IntPtr.Zero);
    return ok;
}
'@
    }
    try {
        $handle = (Get-Process -Id $PID).Handle
        [DRV.TokenPriv]::Enable($handle, $Privilege) | Out-Null
    } catch {}
}

function Enable-RegistryPrivileges {
    Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
    Enable-TokenPrivilege "SeRestorePrivilege"
    Enable-TokenPrivilege "SeBackupPrivilege"
    Enable-TokenPrivilege "SeDebugPrivilege"
}

if (-not ([System.Management.Automation.PSTypeName]'DRV.NativeHelper').Type) {
    Add-Type -Namespace DRV -Name NativeHelper -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError=true)]
public static extern IntPtr OpenProcess(uint processAccess, bool bInheritHandle, int processId);

[DllImport("kernel32.dll", SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool CloseHandle(IntPtr hObject);

[DllImport("advapi32.dll", SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool OpenProcessToken(IntPtr ProcessHandle, uint DesiredAccess, out IntPtr TokenHandle);

[DllImport("advapi32.dll", SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool DuplicateTokenEx(
    IntPtr hExistingToken, uint dwDesiredAccess, IntPtr lpTokenAttributes,
    int ImpersonationLevel, int TokenType, out IntPtr phNewToken);

[DllImport("advapi32.dll", SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool ImpersonateLoggedOnUser(IntPtr hToken);

[DllImport("advapi32.dll", SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool RevertToSelf();

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
public static extern int RegCreateKeyEx(
    UIntPtr hKey, string lpSubKey, int Reserved, string lpClass,
    int dwOptions, int samDesired, IntPtr lpSecurityAttributes,
    out IntPtr phkResult, out int lpdwDisposition);

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
public static extern int RegOpenKeyEx(
    UIntPtr hKey, string subKey, int ulOptions, int samDesired, out IntPtr phkResult);

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
public static extern int RegSetValueEx(
    IntPtr hKey, string lpValueName, int Reserved, int dwType, byte[] lpData, int cbData);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegCloseKey(IntPtr hKey);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegSetKeySecurity(
    IntPtr hKey, int SecurityInformation, IntPtr pSecurityDescriptor);

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(
    string StringSecurityDescriptor, uint StringSDRevision,
    out IntPtr SecurityDescriptor, out uint SecurityDescriptorSize);

[DllImport("kernel32.dll", SetLastError=true)]
public static extern IntPtr LocalFree(IntPtr hMem);

[DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Auto)]
public static extern IntPtr OpenSCManager(string lpMachineName, string lpDatabaseName, uint dwDesiredAccess);

[DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Auto)]
public static extern IntPtr OpenService(IntPtr hSCManager, string lpServiceName, uint dwDesiredAccess);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool CloseServiceHandle(IntPtr hSCObject);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool SetServiceObjectSecurity(IntPtr hService, int SecurityInformation, IntPtr pSecurityDescriptor);

public static readonly UIntPtr HKLM = new UIntPtr(0x80000002u);
public const int KEY_ALL_ACCESS              = 0xF003F;
public const int KEY_SET_VALUE               = 0x0002;
public const int REG_OPTION_NON_VOLATILE     = 0;
public const int REG_OPTION_BACKUP_RESTORE   = 0x00000004;
public const int REG_DWORD                   = 4;
public const int REG_BINARY                  = 3;
public const int OWNER_SECURITY_INFORMATION  = 0x00000001;
public const int DACL_SECURITY_INFORMATION   = 0x00000004;

public const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
public const uint PROCESS_QUERY_INFORMATION         = 0x0400;
public const uint TOKEN_ALL_ACCESS                  = 0x000F01FF;
public const uint TOKEN_DUPLICATE                   = 0x0002;
public const uint TOKEN_QUERY                       = 0x0008;
public const uint TOKEN_IMPERSONATE                 = 0x0004;
public const int SecurityImpersonation              = 2;
public const int TokenImpersonation                 = 2;

public static bool ApplyKeySddl(string subKey, string sddl, int siFlags) {
    IntPtr hKey = IntPtr.Zero;
    int disp = 0;
    int ret = RegOpenKeyEx(HKLM, subKey, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0) {
        ret = RegCreateKeyEx(HKLM, subKey, 0, null, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, IntPtr.Zero, out hKey, out disp);
    }
    if (ret != 0 || hKey == IntPtr.Zero) return false;
    try {
        IntPtr pSd = IntPtr.Zero; uint sdSize = 0;
        if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out pSd, out sdSize))
            return false;
        try {
            return RegSetKeySecurity(hKey, siFlags, pSd) == 0;
        } finally {
            LocalFree(pSd);
        }
    } finally {
        RegCloseKey(hKey);
    }
}

public static bool SetDwordWithBackupRestore(string subKey, string valueName, int value) {
    IntPtr hKey = IntPtr.Zero;
    int disp = 0;
    int ret = RegCreateKeyEx(HKLM, subKey, 0, null, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, IntPtr.Zero, out hKey, out disp);
    if (ret != 0) {
        ret = RegOpenKeyEx(HKLM, subKey, REG_OPTION_BACKUP_RESTORE, KEY_SET_VALUE, out hKey);
    }
    if (ret != 0 || hKey == IntPtr.Zero) return false;
    try {
        byte[] data = BitConverter.GetBytes(value);
        return RegSetValueEx(hKey, valueName, 0, REG_DWORD, data, 4) == 0;
    } finally {
        RegCloseKey(hKey);
    }
}

public static bool SetBinaryWithBackupRestore(string subKey, string valueName, byte[] data) {
    IntPtr hKey = IntPtr.Zero;
    int disp = 0;
    int ret = RegCreateKeyEx(HKLM, subKey, 0, null, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, IntPtr.Zero, out hKey, out disp);
    if (ret != 0) {
        ret = RegOpenKeyEx(HKLM, subKey, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, out hKey);
    }
    if (ret != 0 || hKey == IntPtr.Zero) return false;
    try {
        return RegSetValueEx(hKey, valueName, 0, REG_BINARY, data, data.Length) == 0;
    } finally {
        RegCloseKey(hKey);
    }
}

public static byte[] SddlToBytes(string sddl) {
    IntPtr pSd = IntPtr.Zero; uint sdSize = 0;
    if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out pSd, out sdSize))
        return null;
    try {
        byte[] bytes = new byte[(int)sdSize];
        System.Runtime.InteropServices.Marshal.Copy(pSd, bytes, 0, (int)sdSize);
        return bytes;
    } finally {
        LocalFree(pSd);
    }
}

public static bool SetServiceDacl(string serviceName, string sddl) {
    IntPtr pSd = IntPtr.Zero; uint sdSize = 0;
    if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out pSd, out sdSize))
        return false;
    try {
        uint[] managerAccesses = { 0xF003Fu, 0x0001u };
        uint[] serviceAccesses = { 0xF01FFu, 0x00040000u | 0x00020000u };
        foreach (uint ma in managerAccesses) {
            IntPtr hScm = OpenSCManager(null, null, ma);
            if (hScm == IntPtr.Zero) continue;
            try {
                foreach (uint sa in serviceAccesses) {
                    IntPtr hSvc = OpenService(hScm, serviceName, sa);
                    if (hSvc == IntPtr.Zero) continue;
                    try {
                        if (SetServiceObjectSecurity(hSvc, 0x4, pSd)) return true;
                    } finally { CloseServiceHandle(hSvc); }
                }
            } finally { CloseServiceHandle(hScm); }
        }
        return false;
    } finally { LocalFree(pSd); }
}
'@
}

$script:TI_SID = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"

# SDDL для блокировки ТОЛЬКО записи/удаления/смены прав (DCLCWPSDWDWO = 0x000D0026),
# при полном сохранении права ЧТЕНИЯ (KR = KEY_READ) для SYSTEM, TrustedInstaller, служб и приложений.
# Благодаря этому система (drvinst.exe, UsoSvc, DsmSvc, MoUSOCoreWorker) гарантированно ЧИТАЕТ
# запрещающие параметры, но НЕ МОЖЕТ их удалить или сбросить!
# Буквы SW/LO здесь недопустимы: для реестра SW = KEY_ENUMERATE_SUB_KEYS (0x8), и запрет на него
# не даёт SYSTEM открыть раздел с KEY_READ — политика молча перестаёт действовать.
$script:READONLY_LOCK_SDDL = "O:BAD:PAI" +
    "(D;OICI;DCLCWPSDWDWO;;;SY)" +
    "(D;OICI;DCLCWPSDWDWO;;;$script:TI_SID)" +
    "(D;OICI;DCLCWPSDWDWO;;;LS)" +
    "(D;OICI;DCLCWPSDWDWO;;;NS)" +
    "(A;OICI;KA;;;BA)" +
    "(A;OICI;KR;;;SY)" +
    "(A;OICI;KR;;;BU)" +
    "(A;OICI;KR;;;LS)" +
    "(A;OICI;KR;;;NS)" +
    "(A;OICI;KR;;;AC)"

$script:RESTORE_ALLOW_SDDL = "O:BAD:PAI" +
    "(A;OICI;KA;;;BA)" +
    "(A;OICI;KA;;;SY)" +
    "(A;OICI;KR;;;BU)" +
    "(A;OICI;KR;;;LS)" +
    "(A;OICI;KR;;;NS)" +
    "(A;OICI;KR;;;AC)"

function Invoke-AsTrustedInstaller {
    param([scriptblock]$ScriptBlock)
    Enable-RegistryPrivileges

    for ($attempt = 1; $attempt -le 3; $attempt++) {
        $tiSvc = Get-Service "TrustedInstaller" -ErrorAction SilentlyContinue
        if (-not $tiSvc) { return $false }
        if ($tiSvc.Status -ne 'Running') {
            try {
                Start-Service "TrustedInstaller" -ErrorAction Stop
                $dl = (Get-Date).AddSeconds(6)
                while ((Get-Service "TrustedInstaller").Status -ne 'Running' -and (Get-Date) -lt $dl) {
                    Start-Sleep -Milliseconds 100
                }
            } catch {
                Start-Sleep -Milliseconds 300
                continue
            }
        }

        $tiProc = Get-Process -Name "TrustedInstaller" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $tiProc) { Start-Sleep -Milliseconds 300; continue }

        $winlogonProc = Get-Process -Name "winlogon" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $winlogonProc) { return $false }

        $hWinlogon = [DRV.NativeHelper]::OpenProcess([DRV.NativeHelper]::PROCESS_QUERY_INFORMATION, $false, $winlogonProc.Id)
        if ($hWinlogon -eq [IntPtr]::Zero) {
            $hWinlogon = [DRV.NativeHelper]::OpenProcess([DRV.NativeHelper]::PROCESS_QUERY_LIMITED_INFORMATION, $false, $winlogonProc.Id)
        }
        if ($hWinlogon -eq [IntPtr]::Zero) { continue }

        try {
            $hSysToken = [IntPtr]::Zero
            $sysAccess = [DRV.NativeHelper]::TOKEN_DUPLICATE -bor [DRV.NativeHelper]::TOKEN_QUERY -bor [DRV.NativeHelper]::TOKEN_IMPERSONATE
            if (-not [DRV.NativeHelper]::OpenProcessToken($hWinlogon, $sysAccess, [ref]$hSysToken)) {
                [DRV.NativeHelper]::OpenProcessToken($hWinlogon, [DRV.NativeHelper]::TOKEN_ALL_ACCESS, [ref]$hSysToken) | Out-Null
            }
            if ($hSysToken -eq [IntPtr]::Zero) { continue }

            try {
                $hSysImp = [IntPtr]::Zero
                [DRV.NativeHelper]::DuplicateTokenEx($hSysToken, [DRV.NativeHelper]::TOKEN_ALL_ACCESS, [IntPtr]::Zero, 2, 2, [ref]$hSysImp) | Out-Null
                if ($hSysImp -eq [IntPtr]::Zero) { continue }

                try {
                    if (-not [DRV.NativeHelper]::ImpersonateLoggedOnUser($hSysImp)) { continue }
                    $hTiProc = [DRV.NativeHelper]::OpenProcess([DRV.NativeHelper]::PROCESS_QUERY_INFORMATION, $false, $tiProc.Id)
                    if ($hTiProc -eq [IntPtr]::Zero) {
                        $hTiProc = [DRV.NativeHelper]::OpenProcess([DRV.NativeHelper]::PROCESS_QUERY_LIMITED_INFORMATION, $false, $tiProc.Id)
                    }
                    if ($hTiProc -eq [IntPtr]::Zero) {
                        [DRV.NativeHelper]::RevertToSelf() | Out-Null
                        continue
                    }

                    try {
                        $hTiToken = [IntPtr]::Zero
                        if (-not [DRV.NativeHelper]::OpenProcessToken($hTiProc, [DRV.NativeHelper]::TOKEN_ALL_ACCESS, [ref]$hTiToken)) {
                            [DRV.NativeHelper]::OpenProcessToken($hTiProc, $sysAccess, [ref]$hTiToken) | Out-Null
                        }
                        if ($hTiToken -eq [IntPtr]::Zero) {
                            [DRV.NativeHelper]::RevertToSelf() | Out-Null
                            continue
                        }

                        try {
                            $hTiImp = [IntPtr]::Zero
                            [DRV.NativeHelper]::DuplicateTokenEx($hTiToken, [DRV.NativeHelper]::TOKEN_ALL_ACCESS, [IntPtr]::Zero, 2, 2, [ref]$hTiImp) | Out-Null
                            if ($hTiImp -eq [IntPtr]::Zero) {
                                [DRV.NativeHelper]::RevertToSelf() | Out-Null
                                continue
                            }

                            try {
                                [DRV.NativeHelper]::RevertToSelf() | Out-Null
                                if (-not [DRV.NativeHelper]::ImpersonateLoggedOnUser($hTiImp)) { continue }
                                try {
                                    Enable-RegistryPrivileges
                                    & $ScriptBlock
                                    return $true
                                } finally {
                                    [DRV.NativeHelper]::RevertToSelf() | Out-Null
                                }
                            } finally {
                                [DRV.NativeHelper]::CloseHandle($hTiImp) | Out-Null
                            }
                        } finally {
                            [DRV.NativeHelper]::CloseHandle($hTiToken) | Out-Null
                        }
                    } finally {
                        [DRV.NativeHelper]::CloseHandle($hTiProc) | Out-Null
                    }
                } finally {
                    [DRV.NativeHelper]::CloseHandle($hSysImp) | Out-Null
                }
            } finally {
                [DRV.NativeHelper]::CloseHandle($hSysToken) | Out-Null
            }
        } finally {
            [DRV.NativeHelper]::CloseHandle($hWinlogon) | Out-Null
        }
    }
    return $false
}

function Unlock-RegistryKey {
    param([string]$SubKey)
    Enable-RegistryPrivileges
    $siFlags = [DRV.NativeHelper]::OWNER_SECURITY_INFORMATION -bor [DRV.NativeHelper]::DACL_SECURITY_INFORMATION
    $ok = [DRV.NativeHelper]::ApplyKeySddl($SubKey, $script:RESTORE_ALLOW_SDDL, $siFlags)
    if (-not $ok) {
        $capturedKey  = $SubKey
        $capturedSddl = $script:RESTORE_ALLOW_SDDL
        Invoke-AsTrustedInstaller {
            [DRV.NativeHelper]::ApplyKeySddl($capturedKey, $capturedSddl, 5) | Out-Null
        } | Out-Null
    }
}

function Lock-RegistryKeyReadOnly {
    param([string]$SubKey)
    Enable-RegistryPrivileges
    $siFlags = [DRV.NativeHelper]::OWNER_SECURITY_INFORMATION -bor [DRV.NativeHelper]::DACL_SECURITY_INFORMATION
    $ok = [DRV.NativeHelper]::ApplyKeySddl($SubKey, $script:READONLY_LOCK_SDDL, $siFlags)
    if (-not $ok) {
        $capturedKey  = $SubKey
        $capturedSddl = $script:READONLY_LOCK_SDDL
        Invoke-AsTrustedInstaller {
            [DRV.NativeHelper]::ApplyKeySddl($capturedKey, $capturedSddl, 5) | Out-Null
        } | Out-Null
    }
}

function Set-ProtectedDword {
    param(
        [string]$SubKey,
        [string]$Name,
        [int]$Value,
        [switch]$LockAfter
    )
    Unlock-RegistryKey -SubKey $SubKey
    $psPath = "HKLM:\$SubKey"
    $written = $false
    try {
        if (-not (Test-Path $psPath)) { New-Item -Path $psPath -Force -ErrorAction Stop | Out-Null }
        Set-ItemProperty -Path $psPath -Name $Name -Value $Value -Type DWord -Force -ErrorAction Stop
        $written = $true
    } catch {
        $written = [DRV.NativeHelper]::SetDwordWithBackupRestore($SubKey, $Name, $Value)
        if (-not $written) {
            $ck = $SubKey; $cn = $Name; $cv = $Value
            Invoke-AsTrustedInstaller {
                [DRV.NativeHelper]::SetDwordWithBackupRestore($ck, $cn, $cv) | Out-Null
            } | Out-Null
            $valCheck = (Get-ItemProperty -Path $psPath -Name $Name -ErrorAction SilentlyContinue).$Name
            $written = ($valCheck -eq $Value)
        }
    }
    if ($LockAfter) {
        Lock-RegistryKeyReadOnly -SubKey $SubKey
    }
    return $written
}

function Get-AllControlSetPaths {
    param([string]$ServiceName)
    $paths = [System.Collections.Generic.List[string]]::new()
    try {
        $csNames = (Get-Item "HKLM:\SYSTEM" -ErrorAction SilentlyContinue).GetSubKeyNames() |
                   Where-Object { $_ -match '^ControlSet\d+$' }
        foreach ($cs in $csNames) {
            $p = "SYSTEM\$cs\Services\$ServiceName"
            if (Test-Path "HKLM:\$p") { $paths.Add($p) | Out-Null }
        }
    } catch {}
    $cc = "SYSTEM\CurrentControlSet\Services\$ServiceName"
    if ((Test-Path "HKLM:\$cc") -and (-not $paths.Contains($cc))) { $paths.Add($cc) | Out-Null }
    return $paths.ToArray() | Select-Object -Unique
}

# ==============================================================================
# Списки целевых ключей, служб и задач планировщика
# ==============================================================================

$script:DriverTasks = @(
    "\Microsoft\Windows\Device Setup\Metadata Refresh",
    "\Microsoft\Windows\Plug and Play\Device Install Group Policy",
    "\Microsoft\Windows\Plug and Play\Device Install Reboot Required",
    "\Microsoft\Windows\Plug and Play\Sysprep Generalize Drivers",
    "\Microsoft\Windows\InstallService\ScanForUpdates",
    "\Microsoft\Windows\InstallService\ScanForUpdatesAsUser",
    "\Microsoft\Windows\InstallService\SmartRetry",
    "\Microsoft\Windows\InstallService\WakeUpAndContinueUpdates",
    "\Microsoft\Windows\InstallService\WakeUpAndScanForUpdates"
)

$script:LockedRegKeys = @(
    "SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching",
    "SOFTWARE\Policies\Microsoft\Windows\DriverSearching",
    "SOFTWARE\Policies\Microsoft\Windows\DeviceInstall\Settings",
    "SOFTWARE\Microsoft\Windows\CurrentVersion\DeviceInstaller",
    "SOFTWARE\Policies\Microsoft\Windows\Device Metadata",
    "SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata",
    "SOFTWARE\Microsoft\PolicyManager\current\device\Update",
    "SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate",
    "SOFTWARE\Microsoft\WindowsUpdate\UX\Settings"
)

# ==============================================================================
# Блокировка / Разблокировка задач Планировщика
# ==============================================================================

function Set-TaskXmlEnabled {
    param([string]$TaskFilePath, [bool]$Enabled)
    if (-not (Test-Path $TaskFilePath)) { return $false }
    $valStr = if ($Enabled) { "true" } else { "false" }
    try {
        $doc = New-Object System.Xml.XmlDocument
        $doc.PreserveWhitespace = $true
        try {
            $doc.Load($TaskFilePath)
        } catch {
            $rawXml = Get-Content -Path $TaskFilePath -Raw -ErrorAction Stop
            $doc.LoadXml($rawXml)
        }
        $nsUri = $doc.DocumentElement.NamespaceURI
        $nsMgr = New-Object System.Xml.XmlNamespaceManager($doc.NameTable)
        if ($nsUri) { $nsMgr.AddNamespace("t", $nsUri) }
        $enabledNode = if ($nsUri) { $doc.SelectSingleNode("//t:Settings/t:Enabled", $nsMgr) } else { $doc.SelectSingleNode("//Settings/Enabled") }
        if ($null -ne $enabledNode) {
            $enabledNode.InnerText = $valStr
        } else {
            $settingsNode = if ($nsUri) { $doc.SelectSingleNode("//t:Settings", $nsMgr) } else { $doc.SelectSingleNode("//Settings") }
            if ($null -ne $settingsNode) {
                $newNode = $doc.CreateElement("Enabled", $nsUri)
                $newNode.InnerText = $valStr
                $settingsNode.AppendChild($newNode) | Out-Null
            }
        }
        $sw = New-Object System.IO.StreamWriter($TaskFilePath, $false, [System.Text.Encoding]::Unicode)
        try {
            $doc.Save($sw)
        } finally {
            $sw.Close()
        }
        return $true
    } catch {
        return $false
    }
}

function Disable-DriverTask {
    param([string]$TaskFullPath)
    $lastSlash  = $TaskFullPath.LastIndexOf('\')
    $taskFolder = $TaskFullPath.Substring(0, $lastSlash + 1)
    $taskName   = $TaskFullPath.Substring($lastSlash + 1)
    $taskFile   = Join-Path "$env:SystemRoot\System32\Tasks" $TaskFullPath.TrimStart('\')

    if (-not (Test-Path $taskFile)) {
        return
    }

    $tcKey = "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree" + $TaskFullPath
    if (Test-Path "HKLM:\$tcKey") {
        Unlock-RegistryKey -SubKey $tcKey
    }

    try {
        Enable-RegistryPrivileges
        & takeown.exe /F $taskFile 2>&1 | Out-Null
        & icacls.exe $taskFile /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
        & icacls.exe $taskFile /remove:d "*S-1-5-18" 2>&1 | Out-Null
        & icacls.exe $taskFile /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
    } catch {}

    try {
        Disable-ScheduledTask -TaskPath $taskFolder -TaskName $taskName -ErrorAction SilentlyContinue | Out-Null
    } catch {}
    & schtasks.exe /Change /TN $TaskFullPath /Disable 2>&1 | Out-Null

    Set-TaskXmlEnabled -TaskFilePath $taskFile -Enabled $false | Out-Null

    try {
        & icacls.exe $taskFile /deny "*S-1-5-18:(W,D,WDAC,WO)" 2>&1 | Out-Null
        & icacls.exe $taskFile /deny "NT SERVICE\TrustedInstaller:(W,D,WDAC,WO)" 2>&1 | Out-Null
    } catch {}

    if (Test-Path "HKLM:\$tcKey") {
        Lock-RegistryKeyReadOnly -SubKey $tcKey
    }
    Write-Success "Заблокирована задача: $TaskFullPath"
}

function Enable-DriverTask {
    param([string]$TaskFullPath)
    $lastSlash  = $TaskFullPath.LastIndexOf('\')
    $taskFolder = $TaskFullPath.Substring(0, $lastSlash + 1)
    $taskName   = $TaskFullPath.Substring($lastSlash + 1)
    $taskFile   = Join-Path "$env:SystemRoot\System32\Tasks" $TaskFullPath.TrimStart('\')

    $tcKey = "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree" + $TaskFullPath
    if (Test-Path "HKLM:\$tcKey") {
        Unlock-RegistryKey -SubKey $tcKey
    }

    if (-not (Test-Path $taskFile)) {
        return
    }

    try {
        Enable-RegistryPrivileges
        & takeown.exe /F $taskFile 2>&1 | Out-Null
        & icacls.exe $taskFile /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
        & icacls.exe $taskFile /remove:d "*S-1-5-18" 2>&1 | Out-Null
        & icacls.exe $taskFile /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

        Set-TaskXmlEnabled -TaskFilePath $taskFile -Enabled $true | Out-Null
    } catch {}

    try {
        Enable-ScheduledTask -TaskPath $taskFolder -TaskName $taskName -ErrorAction SilentlyContinue | Out-Null
    } catch {}
    & schtasks.exe /Change /TN $TaskFullPath /Enable 2>&1 | Out-Null
    Write-Success "Восстановлена задача: $TaskFullPath"
}

# ==============================================================================
# Блокировка / Разблокировка службы DsmSvc (Device Setup Manager)
# ==============================================================================

function Disable-DeviceSetupService {
    $servicesToBlock = @("DsmSvc", "wuqisvc")
    $backupKey = "HKLM:\SOFTWARE\WUBlocker\DriverTriggerBackup"
    if (-not (Test-Path $backupKey)) { New-Item -Path $backupKey -Force | Out-Null }

    foreach ($svc in $servicesToBlock) {
        $svcObj = Get-Service -Name $svc -ErrorAction SilentlyContinue
        if (-not $svcObj -and -not (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$svc")) {
            continue
        }

        $allPaths = Get-AllControlSetPaths -ServiceName $svc
        foreach ($relPath in $allPaths) {
            Unlock-RegistryKey -SubKey $relPath
            if (Test-Path "HKLM:\$relPath\Security") {
                Unlock-RegistryKey -SubKey "$relPath\Security"
            }
            if (Test-Path "HKLM:\$relPath\TriggerInfo") {
                Unlock-RegistryKey -SubKey "$relPath\TriggerInfo"
            }
        }

        try {
            if ($svcObj -and $svcObj.Status -eq 'Running') {
                Stop-Service -Name $svc -Force -ErrorAction SilentlyContinue
                Write-Success "Остановлена служба: $svc"
            }
        } catch {}

        # Сохранение и удаление триггеров запуска от сети (FIRST_IP_ADDRESS_ARRIVAL и др.)
        $trigPath = "HKLM:\SYSTEM\CurrentControlSet\Services\$svc\TriggerInfo"
        if (Test-Path $trigPath) {
            $existingBackup = (Get-ItemProperty -Path $backupKey -Name $svc -ErrorAction SilentlyContinue).$svc
            if (-not $existingBackup) {
                $tmpReg = [IO.Path]::GetTempFileName()
                & reg.exe export "HKLM\SYSTEM\CurrentControlSet\Services\$svc\TriggerInfo" $tmpReg /y 2>&1 | Out-Null
                if ($LASTEXITCODE -eq 0 -and (Test-Path $tmpReg)) {
                    $regText = Get-Content $tmpReg -Raw -ErrorAction SilentlyContinue
                    if ($regText) {
                        Set-ItemProperty -Path $backupKey -Name $svc -Value $regText -Type String -Force
                    }
                }
                Remove-Item $tmpReg -Force -ErrorAction SilentlyContinue
            }
        }

        & sc.exe triggerinfo $svc delete 2>&1 | Out-Null
        & sc.exe failure $svc reset= 0 actions= "///" 2>&1 | Out-Null
        & sc.exe config $svc start= disabled 2>&1 | Out-Null

        # Блокировка DACL службы в SCM (запрет запуска и изменения конфигурации для SYSTEM/TI)
        $svcLockSddl = "D:(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(D;;DCRPWPWDWO;;;SY)(D;;DCRPWPWDWO;;;$script:TI_SID)(D;;DCRPWPWDWO;;;LS)(D;;DCRPWPWDWO;;;NS)(A;;CCLCSWLOCRRC;;;SY)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)"
        $r = & sc.exe sdset $svc $svcLockSddl 2>&1
        if ($LASTEXITCODE -ne 0) {
            $cs = $svc; $cl = $svcLockSddl
            Invoke-AsTrustedInstaller {
                [DRV.NativeHelper]::SetServiceDacl($cs, $cl) | Out-Null
            } | Out-Null
        }
        $sdBytes = [DRV.NativeHelper]::SddlToBytes("O:SYG:SY$svcLockSddl")

        foreach ($relPath in $allPaths) {
            if (Test-Path "HKLM:\$relPath\TriggerInfo") {
                Remove-Item -Path "HKLM:\$relPath\TriggerInfo" -Recurse -Force -ErrorAction SilentlyContinue
                & reg.exe delete "HKLM\$relPath\TriggerInfo" /f 2>&1 | Out-Null
            }
            Remove-ItemProperty -Path "HKLM:\$relPath" -Name "Security" -Force -ErrorAction SilentlyContinue
            Set-ProtectedDword -SubKey $relPath -Name "Start" -Value 4 | Out-Null
            Set-ProtectedDword -SubKey $relPath -Name "DelayedAutoStart" -Value 0 | Out-Null
            if ($sdBytes) {
                [DRV.NativeHelper]::SetBinaryWithBackupRestore("$relPath\Security", "Security", $sdBytes) | Out-Null
                Lock-RegistryKeyReadOnly -SubKey "$relPath\Security"
            }
            Lock-RegistryKeyReadOnly -SubKey $relPath
        }
        Write-Success "Служба $svc отключена, сетевые триггеры удалены, ключ заблокирован от перезаписи"
    }
}

function Enable-DeviceSetupService {
    $servicesToRestore = @("DsmSvc", "wuqisvc")
    $backupKey = "HKLM:\SOFTWARE\WUBlocker\DriverTriggerBackup"
    $defaultSvcSddl = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)"
    $sdBytes = [DRV.NativeHelper]::SddlToBytes("O:SYG:SY$defaultSvcSddl")

    foreach ($svc in $servicesToRestore) {
        if (-not (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$svc")) { continue }

        $allPaths = Get-AllControlSetPaths -ServiceName $svc
        foreach ($relPath in $allPaths) {
            Unlock-RegistryKey -SubKey $relPath
            if (Test-Path "HKLM:\$relPath\Security") {
                Unlock-RegistryKey -SubKey "$relPath\Security"
            }
            Remove-ItemProperty -Path "HKLM:\$relPath" -Name "Security" -Force -ErrorAction SilentlyContinue
            Set-ProtectedDword -SubKey $relPath -Name "Start" -Value 3 | Out-Null
            if ($sdBytes) {
                [DRV.NativeHelper]::SetBinaryWithBackupRestore("$relPath\Security", "Security", $sdBytes) | Out-Null
            }
        }

        $r = & sc.exe sdset $svc $defaultSvcSddl 2>&1
        if ($LASTEXITCODE -ne 0) {
            $cs = $svc; $cd = $defaultSvcSddl
            Invoke-AsTrustedInstaller {
                [DRV.NativeHelper]::SetServiceDacl($cs, $cd) | Out-Null
            } | Out-Null
        }
        & sc.exe config $svc start= demand 2>&1 | Out-Null

        # Восстановление TriggerInfo из резервной копии
        $regExport = (Get-ItemProperty -Path $backupKey -Name $svc -ErrorAction SilentlyContinue).$svc
        if ($regExport) {
            $tmpReg = [IO.Path]::GetTempFileName() + ".reg"
            try {
                Set-Content -Path $tmpReg -Value $regExport -Encoding Unicode -Force
                & reg.exe import $tmpReg 2>&1 | Out-Null
                Remove-ItemProperty -Path $backupKey -Name $svc -Force -ErrorAction SilentlyContinue
            } catch {} finally {
                Remove-Item $tmpReg -Force -ErrorAction SilentlyContinue
            }
        }
        Write-Success "Служба $svc восстановлена в стандартный режим (Вручную)"
    }
}

# ==============================================================================
# Сброс активных фоновых закачек драйверов (BITS / Delivery Optimization / WU)
# ==============================================================================

function Stop-ActiveDriverDownloads {
    Write-Status "Отмена активных фоновых закачек драйверов (BITS / Delivery Optimization)..."

    # Завершение фоновых процессов установки устройств, если они уже начали качать драйвер
    foreach ($procName in @("DeviceSetupManager", "MoUSOCoreWorker", "SIHClient", "upfc")) {
        Get-Process -Name $procName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }

    # Сброс всех текущих заданий очереди BITS
    & bitsadmin.exe /reset /allusers 2>&1 | Out-Null

    # Остановка служб доставки на время очистки кэша закачек
    foreach ($svc in @("DoSvc", "wuauserv", "UsoSvc", "BITS")) {
        try { Stop-Service -Name $svc -Force -ErrorAction SilentlyContinue } catch {}
    }

    try {
        if (Get-Command Delete-DeliveryOptimizationCache -ErrorAction SilentlyContinue) {
            Delete-DeliveryOptimizationCache -Force -ErrorAction SilentlyContinue | Out-Null
        }
    } catch {}

    # Очистка папки недокачанных пакетов SoftwareDistribution\Download
    $wuDownloadDir = "$env:SystemRoot\SoftwareDistribution\Download"
    if (Test-Path $wuDownloadDir) {
        Get-ChildItem -Path $wuDownloadDir -Force -ErrorAction SilentlyContinue |
            Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
        Write-Success "Очищен кэш фоновых закачек: $wuDownloadDir"
    }
}

# ==============================================================================
# Блокировка / Разблокировка серверов метаданных устройств в hosts
# ==============================================================================

function Set-DriverHostsBlock {
    $hostsPath = "$env:SystemRoot\System32\drivers\etc\hosts"
    if (-not (Test-Path $hostsPath)) { return }
    try {
        attrib.exe -r $hostsPath 2>&1 | Out-Null
        $content = Get-Content -Path $hostsPath -Raw -ErrorAction SilentlyContinue
        if ($null -eq $content) { $content = "" }
        if ($content -notmatch "dmd\.metaservices\.microsoft\.com") {
            $blockLines = "`r`n# [Driver Metadata Block]`r`n0.0.0.0 dmd.metaservices.microsoft.com`r`n0.0.0.0 www.dmd.metaservices.microsoft.com`r`n"
            [System.IO.File]::AppendAllText($hostsPath, $blockLines, [System.Text.UTF8Encoding]::new($false))
            Write-Success "Сервер метаданных устройств (dmd.metaservices.microsoft.com) заблокирован в hosts"
        } else {
            Write-Success "Сервер метаданных устройств уже заблокирован в hosts"
        }
        attrib.exe +r $hostsPath 2>&1 | Out-Null
        & ipconfig.exe /flushdns 2>&1 | Out-Null
    } catch {
        Write-Warn "Не удалось обновить файл hosts: $_"
    }
}

function Remove-DriverHostsBlock {
    $hostsPath = "$env:SystemRoot\System32\drivers\etc\hosts"
    if (-not (Test-Path $hostsPath)) { return }
    try {
        attrib.exe -r $hostsPath 2>&1 | Out-Null
        $lines = Get-Content -Path $hostsPath -ErrorAction SilentlyContinue
        if ($lines) {
            $filtered = $lines | Where-Object {
                $_ -notmatch '^# \[Driver Metadata Block\]' -and
                $_ -notmatch 'dmd\.metaservices\.microsoft\.com'
            }
            $newText = ($filtered -join "`r`n").TrimEnd() + "`r`n"
            [System.IO.File]::WriteAllText($hostsPath, $newText, [System.Text.UTF8Encoding]::new($false))
        }
        attrib.exe +r $hostsPath 2>&1 | Out-Null
        & ipconfig.exe /flushdns 2>&1 | Out-Null
        Write-Success "Блокировка dmd.metaservices.microsoft.com удалена из hosts"
    } catch {
        Write-Warn "Не удалось очистить файл hosts: $_"
    }
}

# ==============================================================================
# Применение всех блокировок реестра (Disable) и восстановление (Enable)
# ==============================================================================

function Disable-AllDriverUpdates {
    Write-Host ""
    Write-Host "==============================================================================" -ForegroundColor Yellow
    Write-Host "   ПОЛНОЕ ОТКЛЮЧЕНИЕ ФОНОВОГО СКАЧИВАНИЯ И СКРЫТНОЙ УСТАНОВКИ ДРАЙВЕРОВ" -ForegroundColor Yellow
    Write-Host "==============================================================================" -ForegroundColor Yellow
    Write-Host ""

    # 1. Отмена активных закачек и блокировка DsmSvc
    Write-Status "[1/6] Остановка активных закачек и отключение Диспетчера установки устройств (DsmSvc)..."
    Stop-ActiveDriverDownloads
    Disable-DeviceSetupService

    # 2. Политики поиска драйверов PnP и Диспетчера устройств
    Write-Status "[2/6] Блокировка автоматического поиска драйверов в Windows Update (DriverSearching)..."
    $drvSearchCur = "SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching"
    Set-ProtectedDword -SubKey $drvSearchCur -Name "SearchOrderConfig"                 -Value 0 | Out-Null
    Set-ProtectedDword -SubKey $drvSearchCur -Name "DontSearchWindowsUpdate"           -Value 1 | Out-Null
    Set-ProtectedDword -SubKey $drvSearchCur -Name "DriverUpdateWizardWuSearchEnabled" -Value 0 -LockAfter | Out-Null

    $drvSearchPol = "SOFTWARE\Policies\Microsoft\Windows\DriverSearching"
    Set-ProtectedDword -SubKey $drvSearchPol -Name "SearchOrderConfig"                 -Value 0 | Out-Null
    Set-ProtectedDword -SubKey $drvSearchPol -Name "DontSearchWindowsUpdate"           -Value 1 | Out-Null
    Set-ProtectedDword -SubKey $drvSearchPol -Name "DontPromptForWindowsUpdate"        -Value 1 | Out-Null
    Set-ProtectedDword -SubKey $drvSearchPol -Name "DriverUpdateWizardWuSearchEnabled" -Value 0 -LockAfter | Out-Null

    $devInstSet = "SOFTWARE\Policies\Microsoft\Windows\DeviceInstall\Settings"
    Set-ProtectedDword -SubKey $devInstSet -Name "DisableSendGenericDriverNotFoundToWER"     -Value 1 | Out-Null
    Set-ProtectedDword -SubKey $devInstSet -Name "DisableSendRequestAdditionalSoftwareToWER" -Value 1 -LockAfter | Out-Null

    $devInstaller = "SOFTWARE\Microsoft\Windows\CurrentVersion\DeviceInstaller"
    Set-ProtectedDword -SubKey $devInstaller -Name "DisableWuSearch" -Value 1 -LockAfter | Out-Null
    Write-Success "Поиск драйверов через интернет (PnP / DeviceInstall / DriverSearching) заблокирован и защищён от сброса"

    # 3. Исключение драйверов из Windows Update, UX и MDM PolicyManager
    Write-Status "[3/6] Исключение драйверов в политиках Windows Update и MDM PolicyManager..."
    $wuPol = "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate"
    Set-ProtectedDword -SubKey $wuPol -Name "ExcludeWUDriversInQualityUpdate" -Value 1 | Out-Null

    $wuPolWow = "SOFTWARE\WOW6432Node\Policies\Microsoft\Windows\WindowsUpdate"
    Set-ProtectedDword -SubKey $wuPolWow -Name "ExcludeWUDriversInQualityUpdate" -Value 1 | Out-Null

    $wuUx = "SOFTWARE\Microsoft\WindowsUpdate\UX\Settings"
    Set-ProtectedDword -SubKey $wuUx -Name "ExcludeWUDriversInQualityUpdate" -Value 1 -LockAfter | Out-Null

    $pmCur = "SOFTWARE\Microsoft\PolicyManager\current\device\Update"
    Set-ProtectedDword -SubKey $pmCur -Name "ExcludeWUDriversInQualityUpdate" -Value 1 -LockAfter | Out-Null

    $pmDef = "SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate"
    Set-ProtectedDword -SubKey $pmDef -Name "value" -Value 1 -LockAfter | Out-Null

    $legacyAu = "SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update"
    Set-ProtectedDword -SubKey $legacyAu -Name "IncludeRecommendedUpdates" -Value 0 | Out-Null
    Write-Success "Загрузка драйверов через Windows Update и UsoSvc/MoUSOCoreWorker полностью запрещена"

    # 4. Блокировка загрузки метаданных устройств и фоновых UWP-панелей (NVIDIA/AMD/Realtek/OEM)
    Write-Status "[4/6] Блокировка загрузки метаданных устройств и скрытной установки UWP-панелей..."
    $metaPol = "SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
    Set-ProtectedDword -SubKey $metaPol -Name "PreventDeviceMetadataFromNetwork" -Value 1 -LockAfter | Out-Null

    $metaCur = "SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata"
    Set-ProtectedDword -SubKey $metaCur -Name "PreventDeviceMetadataFromNetwork" -Value 1 -LockAfter | Out-Null

    $cloudPol = "SOFTWARE\Policies\Microsoft\Windows\CloudContent"
    Set-ProtectedDword -SubKey $cloudPol -Name "DisableWindowsConsumerFeatures" -Value 1 | Out-Null

    $storePol = "SOFTWARE\Policies\Microsoft\WindowsStore"
    Set-ProtectedDword -SubKey $storePol -Name "AutoDownload" -Value 2 | Out-Null

    $cdmPath = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\ContentDeliveryManager"
    if (-not (Test-Path $cdmPath)) { New-Item -Path $cdmPath -Force | Out-Null }
    foreach ($name in @("SilentInstalledAppsEnabled", "OemPreInstalledAppsEnabled", "PreInstalledAppsEnabled", "PreInstalledAppsEverEnabled")) {
        Set-ItemProperty -Path $cdmPath -Name $name -Value 0 -Type DWord -Force -ErrorAction SilentlyContinue
    }
    Write-Success "Скрытная установка фоновых UWP-приложений для оборудования (HSA) и метаданных отключена"

    # 5. Отключение задач Планировщика
    Write-Status "[5/6] Отключение и блокировка задач Планировщика установки устройств..."
    foreach ($task in $script:DriverTasks) {
        Disable-DriverTask -TaskFullPath $task
    }

    # 6. Блокировка в hosts и сохранение маркера
    Write-Status "[6/6] Блокировка серверов метаданных устройств в hosts..."
    Set-DriverHostsBlock

    $markerKey = "HKLM:\SOFTWARE\WUBlocker"
    if (-not (Test-Path $markerKey)) { New-Item -Path $markerKey -Force | Out-Null }
    Set-ItemProperty -Path $markerKey -Name "DriverUpdatesLocked" -Value 1 -Type DWord -Force

    Write-Host ""
    Write-Host "==============================================================================" -ForegroundColor Green
    Write-Host " [ОК] ФОНОВОЕ СКАЧИВАНИЕ И СКРЫТНАЯ УСТАНОВКА ДРАЙВЕРОВ ПОЛНОСТЬЮ ОТКЛЮЧЕНЫ!" -ForegroundColor Green
    Write-Host "==============================================================================" -ForegroundColor Green
    Write-Host " * При подключении к интернету Windows больше НЕ будет качать драйверы" -ForegroundColor Gray
    Write-Host "   для видеокарты, чипсета, звука и периферии." -ForegroundColor Gray
    Write-Host " * Ручная установка любых драйверов (.exe / Диспетчер устройств) и работа" -ForegroundColor Gray
    Write-Host "   флешек, мышек, клавиатур и наушников работают в штатном режиме." -ForegroundColor Gray
}

function Enable-AllDriverUpdates {
    Write-Host ""
    Write-Host "==============================================================================" -ForegroundColor Yellow
    Write-Host "     ВОССТАНОВЛЕНИЕ АВТОМАТИЧЕСКОГО СКАЧИВАНИЯ ДРАЙВЕРОВ (ПО УМОЛЧАНИЮ)" -ForegroundColor Yellow
    Write-Host "==============================================================================" -ForegroundColor Yellow
    Write-Host ""

    # Полная блокировка пункта 2 (WindowsUpdate.ps1 -Action Disable): редирект WU на localhost
    # или переименованная WaaSMedicSvc.dll. Ручной режим пункта 2 — флаг ManualUpdateMode.
    $wuDisabled = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate" -Name "WUServer" -ErrorAction SilentlyContinue).WUServer -eq "http://localhost") -or
                  (Test-Path "$env:SystemRoot\System32\WaaSMedicSvc.dll.wublocker.bak")
    $wuManual   = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\WUBlocker" -Name "ManualUpdateMode" -ErrorAction SilentlyContinue).ManualUpdateMode -eq 1)

    Write-Status "[1/5] Снятие защиты Read-Only с веток реестра..."
    foreach ($subKey in $script:LockedRegKeys) {
        Unlock-RegistryKey -SubKey $subKey
    }
    foreach ($extraKey in @(
        "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
        "SOFTWARE\WOW6432Node\Policies\Microsoft\Windows\WindowsUpdate",
        "SOFTWARE\Policies\Microsoft\Windows\DeviceInstall",
        "SOFTWARE\Policies\Microsoft\Windows\CloudContent",
        "SOFTWARE\Policies\Microsoft\WindowsStore",
        "SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update"
    )) {
        Unlock-RegistryKey -SubKey $extraKey
    }

    Write-Status "[2/5] Восстановление стандартных параметров поиска драйверов в реестре..."
    Set-ProtectedDword -SubKey "SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching" -Name "SearchOrderConfig" -Value 1 | Out-Null
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching" -Name "DontSearchWindowsUpdate" -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching" -Name "DriverUpdateWizardWuSearchEnabled" -Force -ErrorAction SilentlyContinue

    foreach ($polKey in @(
        "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching",
        "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeviceInstall\Settings",
        "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
    )) {
        if (Test-Path $polKey) {
            Remove-Item -Path $polKey -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DeviceInstaller" -Name "DisableWuSearch" -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata" -Name "PreventDeviceMetadataFromNetwork" -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate" -Name "ExcludeWUDriversInQualityUpdate" -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\WOW6432Node\Policies\Microsoft\Windows\WindowsUpdate" -Name "ExcludeWUDriversInQualityUpdate" -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings" -Name "ExcludeWUDriversInQualityUpdate" -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\PolicyManager\current\device\Update" -Name "ExcludeWUDriversInQualityUpdate" -Force -ErrorAction SilentlyContinue
    Set-ProtectedDword -SubKey "SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate" -Name "value" -Value 0 | Out-Null

    Remove-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent" -Name "DisableWindowsConsumerFeatures" -Force -ErrorAction SilentlyContinue
    $cdmPath = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\ContentDeliveryManager"
    if (Test-Path $cdmPath) {
        foreach ($name in @("SilentInstalledAppsEnabled", "OemPreInstalledAppsEnabled", "PreInstalledAppsEnabled", "PreInstalledAppsEverEnabled")) {
            Remove-ItemProperty -Path $cdmPath -Name $name -Force -ErrorAction SilentlyContinue
        }
    }

    if ($wuDisabled) {
        Write-Warn "Обновления Windows полностью отключены в пункте 2 — параметры AutoDownload=2 и IncludeRecommendedUpdates=0 сохранены"
    } else {
        Remove-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update" -Name "IncludeRecommendedUpdates" -Force -ErrorAction SilentlyContinue
        if ($wuManual) {
            Write-Warn "В пункте 2 включён ручной режим обновлений — AutoDownload=2 (без фоновых обновлений Store) сохранён"
        } else {
            Remove-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore" -Name "AutoDownload" -Force -ErrorAction SilentlyContinue
        }
    }

    Write-Success "Политики реестра возвращены к значениям по умолчанию"

    Write-Status "[3/5] Восстановление службы Диспетчера установки устройств (DsmSvc)..."
    Enable-DeviceSetupService

    Write-Status "[4/5] Включение задач Планировщика..."
    foreach ($task in $script:DriverTasks) {
        # Пропускаем только две задачи, которые полная блокировка пункта 2 отключает сама и сама же
        # включает (Enable-UpdateTasks); SmartRetry и WakeUp* иначе остались бы отключены навсегда
        if ($wuDisabled -and ($task -match '\\InstallService\\ScanForUpdates(AsUser)?$')) {
            Write-Warn "Пропуск задачи $task (обновления Windows полностью отключены в пункте 2)"
            continue
        }
        Enable-DriverTask -TaskFullPath $task
    }

    Write-Status "[5/5] Очистка блокировки в файле hosts..."
    Remove-DriverHostsBlock

    Remove-ItemProperty -Path "HKLM:\SOFTWARE\WUBlocker" -Name "DriverUpdatesLocked" -Force -ErrorAction SilentlyContinue

    # Ручной режим пункта 2 — отдельный переключатель: его политики драйверов возвращаем,
    # пока он включён (выключается в пункте 2 → «Включить фоновые обновления»)
    if ($wuManual) {
        foreach ($pol in @(
            @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";   Name = "ExcludeWUDriversInQualityUpdate";  Value = 1 },
            @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"; Name = "SearchOrderConfig";                Value = 0 },
            @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"; Name = "DontSearchWindowsUpdate";          Value = 1 },
            @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata"; Name = "PreventDeviceMetadataFromNetwork"; Value = 1 }
        )) {
            try {
                if (-not (Test-Path $pol.Path)) { New-Item -Path $pol.Path -Force -ErrorAction Stop | Out-Null }
                New-ItemProperty -Path $pol.Path -Name $pol.Name -Value $pol.Value -PropertyType DWord -Force -ErrorAction Stop | Out-Null
            } catch {
                Write-Warn "Не удалось вернуть политику ручного режима $($pol.Name): $_"
            }
        }
        Write-Warn "В пункте 2 включён ручной режим обновлений: драйверы через Windows Update по-прежнему не скачиваются."
        Write-Warn "Чтобы вернуть и их, выключите ручной режим в пункте 2."
    }

    Write-Host ""
    Write-Host "==============================================================================" -ForegroundColor Green
    Write-Host "     [ОК] АВТОМАТИЧЕСКОЕ СКАЧИВАНИЕ ДРАЙВЕРОВ ВОССТАНОВЛЕНО ПО УМОЛЧАНИЮ" -ForegroundColor Green
    Write-Host "==============================================================================" -ForegroundColor Green
}

# ==============================================================================
# Проверка текущего статуса блокировки драйверов
# ==============================================================================

function Show-DriverStatus {
    Write-Host ""
    Write-Host "── Текущий статус защиты от фоновой установки драйверов ──────────────────" -ForegroundColor Yellow

    $checks = @(
        @{
            Label = "Служба DsmSvc (Диспетчер установки устройств)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\DsmSvc" -Name "Start" -EA SilentlyContinue).Start -eq 4) -and
                      (-not (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\DsmSvc\TriggerInfo"))
            BlockedText = "Отключена (Start=4, триггеры сети удалены)"
            EnabledText = "Активна / Разрешён запуск по триггеру сети"
        },
        @{
            Label = "DriverSearching (SearchOrderConfig=0, DontSearchWU=1)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching" -Name "SearchOrderConfig" -EA SilentlyContinue).SearchOrderConfig -eq 0) -and
                      ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching" -Name "DontSearchWindowsUpdate" -EA SilentlyContinue).DontSearchWindowsUpdate -eq 1)
            BlockedText = "Поиск драйверов в WU отключён"
            EnabledText = "Разрешён автопоиск драйверов"
        },
        @{
            Label = "Групповая политика DriverSearching (DontSearchWU=1)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching" -Name "DontSearchWindowsUpdate" -EA SilentlyContinue).DontSearchWindowsUpdate -eq 1) -and
                      ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching" -Name "SearchOrderConfig" -EA SilentlyContinue).SearchOrderConfig -eq 0)
            BlockedText = "Заблокировано политикой"
            EnabledText = "Не заблокировано"
        },
        @{
            Label = "WindowsUpdate Policy (ExcludeWUDriversInQualityUpdate=1)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate" -Name "ExcludeWUDriversInQualityUpdate" -EA SilentlyContinue).ExcludeWUDriversInQualityUpdate -eq 1)
            BlockedText = "Драйверы исключены из WU"
            EnabledText = "Драйверы разрешены в WU"
        },
        @{
            Label = "MDM PolicyManager (current + default ExcludeWUDrivers=1)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\PolicyManager\current\device\Update" -Name "ExcludeWUDriversInQualityUpdate" -EA SilentlyContinue).ExcludeWUDriversInQualityUpdate -eq 1) -and
                      ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\PolicyManager\default\Update\ExcludeWUDriversInQualityUpdate" -Name "value" -EA SilentlyContinue).value -eq 1)
            BlockedText = "Заблокировано на уровне MDM / UsoSvc"
            EnabledText = "Не заблокировано в PolicyManager"
        },
        @{
            Label = "Метаданные устройств (PreventDeviceMetadataFromNetwork=1)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata" -Name "PreventDeviceMetadataFromNetwork" -EA SilentlyContinue).PreventDeviceMetadataFromNetwork -eq 1) -and
                      ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata" -Name "PreventDeviceMetadataFromNetwork" -EA SilentlyContinue).PreventDeviceMetadataFromNetwork -eq 1)
            BlockedText = "Загрузка из сети запрещена"
            EnabledText = "Загрузка из сети разрешена"
        },
        @{
            Label = "Фоновая докачка UWP-панелей (DisableWindowsConsumerFeatures=1)"
            Blocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent" -Name "DisableWindowsConsumerFeatures" -EA SilentlyContinue).DisableWindowsConsumerFeatures -eq 1)
            BlockedText = "Заблокирована"
            EnabledText = "Разрешена"
        }
    )

    $blockedCount = 0
    foreach ($c in $checks) {
        Write-Host ("  {0,-56} : " -f $c.Label) -NoNewline
        if ($c.Blocked) {
            Write-Host "[ЗАБЛОКИРОВАНО] $($c.BlockedText)" -ForegroundColor Green
            $blockedCount++
        } else {
            Write-Host "[АКТИВНО]       $($c.EnabledText)" -ForegroundColor Red
        }
    }

    Write-Host ""
    if ($blockedCount -eq $checks.Count) {
        Write-Host "  Итоговый статус: ██ АВТОСКАЧИВАНИЕ И СКРЫТНАЯ УСТАНОВКА ДРАЙВЕРОВ ПОЛНОСТЬЮ ЗАБЛОКИРОВАНЫ ($blockedCount/$($checks.Count)) ██" -ForegroundColor Green
    } elseif ($blockedCount -eq 0) {
        Write-Host "  Итоговый статус: ██ АВТОУСТАНОВКА ДРАЙВЕРОВ ВКЛЮЧЕНА ПО УМОЛЧАНИЮ (0/$($checks.Count)) ██" -ForegroundColor Red
    } else {
        Write-Host "  Итоговый статус: ЧАСТИЧНО ЗАБЛОКИРОВАНО ($blockedCount из $($checks.Count) пунктов)" -ForegroundColor Yellow
    }
    Write-Host ""
}

# ==============================================================================
# Точка входа
# ==============================================================================

if ($Action -eq "Disable") {
    Disable-AllDriverUpdates
    Show-DriverStatus
} elseif ($Action -eq "Enable") {
    Enable-AllDriverUpdates
    Show-DriverStatus
} else {
    Show-DriverStatus
}
