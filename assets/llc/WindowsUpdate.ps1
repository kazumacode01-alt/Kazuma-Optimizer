# ТГК: https://t.me/LowLatencyCorp, ЮТУБ: https://www.youtube.com/@LowLatencyCorp

param(
    # Enable/Disable — полная блокировка; ManualMode/AutoMode — ручной режим без фоновых загрузок
    [ValidateSet("Enable", "Disable", "Status", "ManualMode", "AutoMode")]
    [string]$Action
)

Set-ExecutionPolicy Bypass -Scope Process -Force

if (-NOT ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole] "Administrator")) {
    Write-Host "This script must be run as Administrator. Restarting elevated..." -ForegroundColor Red
    $relaunchArgs = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    # Передаём режим в повышенный процесс, иначе он откроет интерактивное меню вместо запрошенного действия
    if ($Action) { $relaunchArgs += " -Action $Action" }
    Start-Process powershell.exe -ArgumentList $relaunchArgs -Verb RunAs
    exit
}
Write-Host " - Running as Administrator: OK" -ForegroundColor Green

$ErrorActionPreference = "Continue"

function Write-Status  { param($msg) Write-Host "[*] $msg" -ForegroundColor Cyan }
function Write-Success { param($msg) Write-Host "[✓] $msg" -ForegroundColor Green }
function Write-ErrorMsg{ param($msg) Write-Host "[✗] $msg" -ForegroundColor Red }
function Write-Warn    { param($msg) Write-Host "[!] $msg" -ForegroundColor Yellow }

$script:InSafeMode = $false
try {
    $safeBoot = (Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Control\SafeBoot\Option" -ErrorAction SilentlyContinue).OptionValue
    if ($null -ne $safeBoot) { $script:InSafeMode = $true }
} catch {}
if (-not $script:InSafeMode) {
    try {
        $smVal = (Get-CimInstance -ClassName Win32_ComputerSystem -ErrorAction SilentlyContinue).BootupState
        if ($smVal -match "safe|fail-safe") { $script:InSafeMode = $true }
    } catch {}
}
if ($script:InSafeMode) {
    Write-Status "Safe Mode detected — Task Scheduler service will be started as needed."
}

$script:ScheduleSvcStarted = $false
$script:SafeBootAddedKeys  = @()

function Start-ScheduleServiceIfNeeded {
    $svc = Get-Service "Schedule" -ErrorAction SilentlyContinue
    if ($null -eq $svc)            { return $false }
    if ($svc.Status -eq 'Running') { return $false }
    try {
        if ($script:InSafeMode) {
            foreach ($sbMode in @("Minimal", "Network")) {
                foreach ($sName in @("Schedule", "TimeBrokerSvc", "DcomLaunch", "RpcSs", "RpcEptMapper")) {
                    $sbKey = "HKLM:\SYSTEM\CurrentControlSet\Control\SafeBoot\$sbMode\$sName"
                    if (-not (Test-Path $sbKey)) {
                        try {
                            New-Item -Path $sbKey -Force -ErrorAction Stop | Out-Null
                            Set-ItemProperty -Path $sbKey -Name "(Default)" -Value "Service" -Type String -Force -ErrorAction SilentlyContinue
                            $script:SafeBootAddedKeys += $sbKey
                        } catch {}
                    }
                }
            }
        }
        Write-Status "Starting Task Scheduler service for task management..."
        try { Start-Service "TimeBrokerSvc" -ErrorAction SilentlyContinue } catch {}
        Start-Service "Schedule" -ErrorAction Stop
        $dl = (Get-Date).AddSeconds(12)
        while ((Get-Service "Schedule" -EA SilentlyContinue).Status -ne 'Running' -and (Get-Date) -lt $dl) {
            Start-Sleep -Milliseconds 200
        }
        if ((Get-Service "Schedule" -EA SilentlyContinue).Status -eq 'Running') {
            Write-Success "Task Scheduler started successfully."
            return $true
        }
        Write-Warn "Task Scheduler did not reach Running state — XML fallback will be used."
        return $false
    } catch {
        Write-Warn "Could not start Task Scheduler: $_ — XML fallback will be used."
        return $false
    }
}

function Stop-ScheduleServiceIfStarted {
    if ($script:ScheduleSvcStarted) {
        try {
            Stop-Service "Schedule" -Force -ErrorAction SilentlyContinue
            $script:ScheduleSvcStarted = $false
        } catch {}
    }
    if ($script:SafeBootAddedKeys -and $script:SafeBootAddedKeys.Count -gt 0) {
        foreach ($sbKey in $script:SafeBootAddedKeys) {
            try { Remove-Item -Path $sbKey -Recurse -Force -ErrorAction SilentlyContinue } catch {}
        }
        $script:SafeBootAddedKeys = @()
    }
}

function Test-ScheduleServiceAvailable {
    $svc = Get-Service "Schedule" -ErrorAction SilentlyContinue
    return ($null -ne $svc -and $svc.Status -eq 'Running')
}

function Get-ScheduledTaskSafe {
    param([string]$TaskPath, [string]$TaskName)
    try {
        return (Get-ScheduledTask -TaskPath $TaskPath -TaskName $TaskName -ErrorAction Stop)
    } catch { }

    try {
        $svc = New-Object -ComObject Schedule.Service
        $svc.Connect()
        $folderPath = $TaskPath.TrimEnd('\')
        if ([string]::IsNullOrEmpty($folderPath)) { $folderPath = "\" }
        $folder = $svc.GetFolder($folderPath)
        $comTask = $folder.GetTask($TaskName)
        if ($comTask) {
            $stateStr = switch ($comTask.State) {
                1 { "Disabled" }
                2 { "Queued" }
                3 { "Ready" }
                4 { "Running" }
                default { if (-not $comTask.Enabled) { "Disabled" } else { "Ready" } }
            }
            return [pscustomobject]@{
                TaskName = $TaskName
                TaskPath = $TaskPath
                State    = $stateStr
            }
        }
    } catch {
        if ($_.Exception.Message -match '0x80070002|0x80070003') {
            return $null
        }
    }

    $relTask = ($TaskPath.TrimStart('\') + $TaskName)
    $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $relTask
    if (Test-Path $taskFilePath) {
        $stateStr = "Ready"
        try {
            $rawXml = Get-Content -LiteralPath $taskFilePath -Raw -ErrorAction Stop
            if ($rawXml -match '<Enabled>\s*false\s*</Enabled>') {
                $stateStr = "Disabled"
            }
        } catch {
            if (Test-TaskFileDeny -TaskPath ("\" + $relTask)) {
                $stateStr = "Disabled"
            }
        }
        return [pscustomobject]@{
            TaskName = $TaskName
            TaskPath = $TaskPath
            State    = $stateStr
        }
    }

    return $null
}


$script:CommunityLinks = @(
    [pscustomobject]@{ Label = "LLC - LOW LATENCY CORP - TELEGRAM"; Url = "https://t.me/LowLatencyCorp" },
    [pscustomobject]@{ Label = "LLC - LOW LATENCY CORP - YOUTUBE"; Url = "https://www.youtube.com/@LowLatencyCorp" },
    [pscustomobject]@{ Label = "LLC - LOW LATENCY CORP - VK"; Url = "https://vk.com/lowlatencycorp" },
    [pscustomobject]@{ Label = "LLC - LOW LATENCY CORP - TIKTOK"; Url = "https://www.tiktok.com/@LowLatencyCorp" }
)

function Test-TerminalHyperlinkSupport {
    try {
        if ([Console]::IsOutputRedirected) { return $false }
    } catch {
        return $false
    }

    try {
        if ($Host -and $Host.UI -and ($null -ne $Host.UI.SupportsVirtualTerminal) -and $Host.UI.SupportsVirtualTerminal) {
            return $true
        }
    } catch { }

    if ($env:WT_SESSION -or $env:TERM_PROGRAM -or ($env:TERM -match 'xterm|screen|tmux|vt100|ansi')) {
        return $true
    }

    return $false
}

function Format-TerminalHyperlink {
    param(
        [Parameter(Mandatory=$true)][string]$Label,
        [Parameter(Mandatory=$true)][string]$Url
    )

    if (Test-TerminalHyperlinkSupport) {
        $esc = [char]27
        return "$esc]8;;$Url$esc\$Label$esc]8;;$esc\"
    }

    return "$Label - $Url"
}

function Show-CommunityLinks {
    param([string]$Title = "Community Links")

    Write-Host ""
    Write-Host $Title -ForegroundColor Yellow
    Write-Host "--------------------------------" -ForegroundColor Yellow
    foreach ($link in $script:CommunityLinks) {
        Write-Host "  " -NoNewline
        Write-Host (Format-TerminalHyperlink -Label $link.Label -Url $link.Url) -ForegroundColor Cyan
    }
    Write-Host ""
}

function Enable-TokenPrivilege {
    param([string]$Privilege)
    if (-not ([System.Management.Automation.PSTypeName]'WUB.TokenPriv').Type) {
        Add-Type -Namespace WUB -Name TokenPriv -MemberDefinition @'
[DllImport("advapi32.dll", ExactSpelling=true, SetLastError=true)]
public static extern bool AdjustTokenPrivileges(
    IntPtr htok, bool disAll, ref TokPriv1Luid newState, int len, IntPtr prev, IntPtr relen);
[DllImport("advapi32.dll", ExactSpelling=true, SetLastError=true)]
public static extern bool OpenProcessToken(IntPtr h, int acc, ref IntPtr phtok);
[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool LookupPrivilegeValue(string host, string name, ref long pluid);
[StructLayout(LayoutKind.Sequential, Pack=1)]
public struct TokPriv1Luid { public int Count; public long Luid; public int Attr; }
public const int SE_PRIVILEGE_ENABLED  = 0x00000002;
public const int TOKEN_QUERY           = 0x00000008;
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
        [WUB.TokenPriv]::Enable($handle, $Privilege) | Out-Null
    } catch { }
}

if (-not ([System.Management.Automation.PSTypeName]'WUB.RegAccess').Type) {
    Add-Type -Namespace WUB -Name RegAccess -MemberDefinition @'
[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
public static extern int RegOpenKeyEx(
    UIntPtr hKey, string subKey, int ulOptions, int samDesired, out IntPtr phkResult);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegCloseKey(IntPtr hKey);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegSetKeySecurity(
    IntPtr hKey, int SecurityInformation, IntPtr pSecurityDescriptor);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegGetKeySecurity(
    IntPtr hKey, int SecurityInformation,
    IntPtr pSecurityDescriptor, ref uint lpcbSecurityDescriptor);

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
public static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(
    string StringSecurityDescriptor, uint StringSDRevision,
    out IntPtr SecurityDescriptor, out uint SecurityDescriptorSize);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool ConvertSecurityDescriptorToStringSecurityDescriptor(
    IntPtr SecurityDescriptor, uint RequestedStringSDRevision,
    int SecurityInformation, out IntPtr StringSecurityDescriptor, out uint StringSecurityDescriptorLen);

[DllImport("kernel32.dll", SetLastError=true)]
public static extern IntPtr LocalFree(IntPtr hMem);

public const int OWNER_SECURITY_INFORMATION = 0x00000001;
public const int DACL_SECURITY_INFORMATION  = 0x00000004;
public const int SACL_SECURITY_INFORMATION  = 0x00000008;

public const int REG_OPTION_BACKUP_RESTORE  = 0x00000004;

public const int KEY_READ              = 0x20019;
public const int KEY_WRITE             = 0x20006;
public const int KEY_ALL_ACCESS        = 0xF003F;

public static readonly UIntPtr HKLM = new UIntPtr(0x80000002u);

public static IntPtr OpenWithBypass(string keyPath, int access) {
    IntPtr hKey;
    int ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, access, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, 0x000E0000 /*READ_CONTROL | WRITE_DAC | WRITE_OWNER*/, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, 0, 0x000E0000, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, 0, 0x00040000 /*WRITE_DAC*/, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, 0x00040000 /*WRITE_DAC*/, out hKey);
    return (ret == 0) ? hKey : IntPtr.Zero;
}

public static bool SetSddl(IntPtr hKey, string sddl, int siFlags) {
    IntPtr pSd = IntPtr.Zero;
    uint   sdSize = 0;
    if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out pSd, out sdSize))
        return false;
    try {
        int r = RegSetKeySecurity(hKey, siFlags, pSd);
        if (r != 0 && (siFlags & DACL_SECURITY_INFORMATION) != 0)
            r = RegSetKeySecurity(hKey, DACL_SECURITY_INFORMATION, pSd);
        return r == 0;
    } finally {
        LocalFree(pSd);
    }
}

public static string GetSddl(IntPtr hKey, int siFlags) {
    IntPtr pStr = IntPtr.Zero; uint len = 0;
    if (!ConvertSecurityDescriptorToStringSecurityDescriptor(
            IntPtr.Zero, 1, siFlags, out pStr, out len)) return null;

    LocalFree(pStr);
    return null;
}
'@ 
}

if (-not ([System.Management.Automation.PSTypeName]'WUB.TIHelper').Type) {
    Add-Type -Namespace WUB -Name TIHelper -MemberDefinition @'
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
public static extern int RegOpenKeyEx(
    UIntPtr hKey, string subKey, int ulOptions, int samDesired, out IntPtr phkResult);

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
public static extern int RegCreateKeyEx(
    UIntPtr hKey, string lpSubKey, int Reserved, string lpClass, int dwOptions,
    int samDesired, IntPtr lpSecurityAttributes, out IntPtr phkResult, out int lpdwDisposition);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegSetValueEx(
    IntPtr hKey, string lpValueName, int Reserved, int dwType, byte[] lpData, int cbData);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegCloseKey(IntPtr hKey);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegSetKeySecurity(
    IntPtr hKey, int SecurityInformation, IntPtr pSecurityDescriptor);

[DllImport("advapi32.dll", SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(
    string StringSecurityDescriptor, uint StringSDRevision,
    out IntPtr SecurityDescriptor, out uint SecurityDescriptorSize);

[DllImport("kernel32.dll", SetLastError=true)]
public static extern IntPtr LocalFree(IntPtr hMem);

public static readonly UIntPtr HKLM               = new UIntPtr(0x80000002u);
public const int KEY_ALL_ACCESS                    = 0xF003F;
public const int KEY_SET_VALUE                     = 0x0002;
public const int REG_OPTION_NON_VOLATILE           = 0;
public const int REG_OPTION_BACKUP_RESTORE         = 0x4;
public const int REG_DWORD                         = 4;
public const int OWNER_SECURITY_INFORMATION        = 0x00000001;
public const int DACL_SECURITY_INFORMATION         = 0x00000004;
public const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
public const uint PROCESS_QUERY_INFORMATION        = 0x0400;
public const uint TOKEN_ALL_ACCESS                 = 0x000F01FF;
public const uint TOKEN_DUPLICATE                  = 0x0002;
public const uint TOKEN_QUERY                      = 0x0008;
public const uint TOKEN_IMPERSONATE                = 0x0004;
public const int SecurityImpersonation             = 2;
public const int TokenImpersonation                = 2;

public static bool SetRegistryDword(string keyPath, string valueName, int value) {
    IntPtr hKey;
    int ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0) return false;
    try {
        byte[] data = BitConverter.GetBytes(value);
        return RegSetValueEx(hKey, valueName, 0, REG_DWORD, data, 4) == 0;
    } finally {
        RegCloseKey(hKey);
    }
}

// Writes raw bytes (REG_BINARY) to a registry value — used to write the service SD directly,
// bypassing SCM access checks that block sc sdset on protected services.
public static bool SetRegistryBinary(string keyPath, string valueName, byte[] data) {
    IntPtr hKey; int disp;
    int ret = RegCreateKeyEx(HKLM, keyPath, 0, null, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, IntPtr.Zero, out hKey, out disp);
    if (ret != 0)
        ret = RegCreateKeyEx(HKLM, keyPath, 0, null, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, IntPtr.Zero, out hKey, out disp);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0) return false;
    try {
        return RegSetValueEx(hKey, valueName, 0, 3 /*REG_BINARY*/, data, data.Length) == 0;
    } finally {
        RegCloseKey(hKey);
    }
}

// Writes a QWord (REG_QWORD = type 11) to a registry value.
// Tries multiple access modes: normal, backup/restore with full access, backup/restore with minimal access.
public const int REG_QWORD = 11;
public static bool SetRegistryQword(string keyPath, string valueName, long value) {
    IntPtr hKey;
    int ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, KEY_SET_VALUE, out hKey);
    if (ret != 0) return false;
    try {
        byte[] data = BitConverter.GetBytes(value);
        return RegSetValueEx(hKey, valueName, 0, REG_QWORD, data, 8) == 0;
    } finally {
        RegCloseKey(hKey);
    }
}

// Converts an SDDL string to the raw binary self-relative security descriptor bytes.
// Returns null on failure.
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

// Reads the raw binary SD from a service's Security registry subkey/value and returns it as SDDL.
// Returns empty string on failure.
[DllImport("advapi32.dll", SetLastError=true)]
public static extern int RegQueryValueEx(
    IntPtr hKey, string lpValueName, IntPtr lpReserved,
    out int lpType, byte[] lpData, ref int lpcbData);

[DllImport("advapi32.dll", CharSet=CharSet.Auto, SetLastError=true)]
[return: MarshalAs(UnmanagedType.Bool)]
public static extern bool ConvertSecurityDescriptorToStringSecurityDescriptor(
    byte[] pSecurityDescriptor, uint RequestedStringSDRevision,
    int SecurityInformation, out IntPtr StringSecurityDescriptor,
    out uint StringSecurityDescriptorLen);

public static string ReadServiceSddl(string keyPath) {
    string[] candidates = keyPath.EndsWith("\\Security", StringComparison.OrdinalIgnoreCase)
        ? new string[] { keyPath }
        : new string[] { keyPath + "\\Security", keyPath };
    foreach (string path in candidates) {
        IntPtr hKey;
        int ret = RegOpenKeyEx(HKLM, path, REG_OPTION_NON_VOLATILE, 0x20019 /*KEY_READ*/, out hKey);
        if (ret != 0)
            ret = RegOpenKeyEx(HKLM, path, REG_OPTION_BACKUP_RESTORE, 0x20019, out hKey);
        if (ret != 0) continue;
        try {
            int    cbData = 0; int dwType = 0;
            RegQueryValueEx(hKey, "Security", IntPtr.Zero, out dwType, null, ref cbData);
            if (cbData <= 0) continue;
            byte[] buf = new byte[cbData];
            if (RegQueryValueEx(hKey, "Security", IntPtr.Zero, out dwType, buf, ref cbData) != 0) continue;
            IntPtr pStr = IntPtr.Zero; uint len = 0;
            if (!ConvertSecurityDescriptorToStringSecurityDescriptor(
                    buf, 1, 0x4 /*DACL_SECURITY_INFORMATION*/, out pStr, out len)) continue;
            try   { return System.Runtime.InteropServices.Marshal.PtrToStringUni(pStr); }
            finally { LocalFree(pStr); }
        } finally {
            RegCloseKey(hKey);
        }
    }
    return "";
}

public static bool ApplySddl(string keyPath, string sddl, int siFlags) {
    IntPtr hKey;
    int ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_NON_VOLATILE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, KEY_ALL_ACCESS, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_BACKUP_RESTORE, 0x000E0000, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_NON_VOLATILE, 0x000E0000, out hKey);
    if (ret != 0)
        ret = RegOpenKeyEx(HKLM, keyPath, REG_OPTION_NON_VOLATILE, 0x00040000, out hKey);
    if (ret != 0) return false;
    try {
        IntPtr pSd; uint sdSize;
        if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out pSd, out sdSize))
            return false;
        try {
            int r = RegSetKeySecurity(hKey, siFlags, pSd);
            if (r != 0 && (siFlags & DACL_SECURITY_INFORMATION) != 0)
                r = RegSetKeySecurity(hKey, DACL_SECURITY_INFORMATION, pSd);
            return r == 0;
        }
        finally { LocalFree(pSd); }
    } finally {
        RegCloseKey(hKey);
    }
}

// ── SCM APIs: used to set the service DACL in SCM memory directly (bypasses sc sdset subprocess)
[DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Auto)]
public static extern IntPtr OpenSCManager(string lpMachineName, string lpDatabaseName, uint dwDesiredAccess);

[DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Auto)]
public static extern IntPtr OpenService(IntPtr hSCManager, string lpServiceName, uint dwDesiredAccess);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool CloseServiceHandle(IntPtr hSCObject);

[DllImport("advapi32.dll", SetLastError=true)]
public static extern bool SetServiceObjectSecurity(IntPtr hService, int SecurityInformation, IntPtr pSecurityDescriptor);

// Sets the SCM in-memory DACL for a service AND updates the registry Security value.
// When called from a TI-impersonated thread, OpenService succeeds for PPL-protected services
// because TI has SERVICE_ALL_ACCESS on every service object.
// sddl may be a full SDDL or DACL-only — only the DACL portion is applied.
public static bool SetServiceDacl(string serviceName, string sddl) {
    IntPtr pSd = IntPtr.Zero; uint sdSize = 0;
    if (!ConvertStringSecurityDescriptorToSecurityDescriptor(sddl, 1, out pSd, out sdSize))
        return false;
    try {
        // Try SC_MANAGER_ALL_ACCESS first, fall back to SC_MANAGER_CONNECT
        uint[] managerAccesses = { 0xF003Fu, 0x0001u };
        // Try SERVICE_ALL_ACCESS first, fall back to WRITE_DAC | READ_CONTROL
        uint[] serviceAccesses = { 0xF01FFu, 0x00040000u | 0x00020000u };
        foreach (uint ma in managerAccesses) {
            IntPtr hScm = OpenSCManager(null, null, ma);
            if (hScm == IntPtr.Zero) continue;
            try {
                foreach (uint sa in serviceAccesses) {
                    IntPtr hSvc = OpenService(hScm, serviceName, sa);
                    if (hSvc == IntPtr.Zero) continue;
                    try {
                        // 0x4 = DACL_SECURITY_INFORMATION
                        bool ok = SetServiceObjectSecurity(hSvc, 0x4, pSd);
                        if (ok) return true;
                    } finally { CloseServiceHandle(hSvc); }
                }
            } finally { CloseServiceHandle(hScm); }
        }
        return false;
    } finally { LocalFree(pSd); }
}
'@ 
}

function Test-ServiceDaclLocked {
    param([string]$ServiceName)

    $sysDenyPattern = '\(D;[^;]*;[^;]+;;;SY\)'

    $sddlRaw = Get-ServiceSddl -ServiceName $ServiceName
    if ($sddlRaw -match $sysDenyPattern) { return $true }

    $regPath = "SYSTEM\CurrentControlSet\Services\$ServiceName"
    try {
        $regSddl = [WUB.TIHelper]::ReadServiceSddl($regPath)
        if ($regSddl -and $regSddl -match $sysDenyPattern) { return $true }
    } catch {}

    foreach ($psPath in @("HKLM:\$regPath\Security", "HKLM:\$regPath")) {
        try {
            $secBytes = (Get-ItemProperty -Path $psPath -Name "Security" -ErrorAction Stop).Security
            if ($secBytes -and $secBytes.Length -gt 0) {
                try {
                    $pStr = [IntPtr]::Zero
                    [uint32]$len = 0
                    $ok = [WUB.TIHelper]::ConvertSecurityDescriptorToStringSecurityDescriptor(
                        $secBytes, 1, 4, [ref]$pStr, [ref]$len)   
                    if ($ok -and $pStr -ne [IntPtr]::Zero) {
                        try {
                            $sddlStr = [System.Runtime.InteropServices.Marshal]::PtrToStringUni($pStr)
                            if ($sddlStr -match $sysDenyPattern) { return $true }
                        } finally {
                            [WUB.TIHelper]::LocalFree($pStr) | Out-Null
                        }
                    }
                } catch {}
            }
        } catch {}
    }

    return $false
}

function Enable-RegistryPrivileges {
    Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
    Enable-TokenPrivilege "SeRestorePrivilege"
    Enable-TokenPrivilege "SeBackupPrivilege"
}

function Clear-LastPInvokeError {
    try { [System.Runtime.InteropServices.Marshal]::SetLastPInvokeError(0) } catch {
        try { [System.Runtime.InteropServices.Marshal]::SetLastWin32Error(0) } catch {}
    }
}

function Invoke-AsTrustedInstaller {
    param([scriptblock]$Action)

    Enable-TokenPrivilege "SeDebugPrivilege"
    try {
        $currentProc = [System.Diagnostics.Process]::GetCurrentProcess()
        [WUB.TokenPriv]::Enable($currentProc.Handle.ToInt64(), "SeDebugPrivilege") | Out-Null
    } catch {}

    $maxAttempts = 5
    for ($attempt = 1; $attempt -le $maxAttempts; $attempt++) {

        $tiSvc = Get-Service "TrustedInstaller" -ErrorAction SilentlyContinue
        if (-not $tiSvc) {
            Write-Warn "TrustedInstaller service not found — cannot impersonate"
            return $false
        }
        if ($tiSvc.Status -ne 'Running') {
            try {
                Start-Service "TrustedInstaller" -ErrorAction Stop
                $deadline = (Get-Date).AddSeconds(8)
                while ((Get-Service "TrustedInstaller").Status -ne 'Running' -and (Get-Date) -lt $deadline) {
                    Start-Sleep -Milliseconds 100
                }
            } catch {
                Write-Warn "Could not start TrustedInstaller service (attempt $attempt): $_"
                Start-Sleep -Milliseconds 500
                continue
            }
        }

        $tiProc = $null
        $procDeadline = (Get-Date).AddSeconds(3)
        while ((Get-Date) -lt $procDeadline) {
            $tiProc = Get-Process -Name "TrustedInstaller" -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($tiProc) { break }
            Start-Sleep -Milliseconds 100
        }
        if (-not $tiProc) {
            Write-Warn "TrustedInstaller process not found (attempt $attempt) — forcing service restart"
            try {
                Stop-Service "TrustedInstaller" -Force -ErrorAction SilentlyContinue
                Start-Sleep -Milliseconds 300
                Start-Service "TrustedInstaller" -ErrorAction Stop
                $procDeadline2 = (Get-Date).AddSeconds(3)
                while ((Get-Date) -lt $procDeadline2) {
                    $tiProc = Get-Process -Name "TrustedInstaller" -ErrorAction SilentlyContinue | Select-Object -First 1
                    if ($tiProc) { break }
                    Start-Sleep -Milliseconds 100
                }
            } catch {
                Write-Warn "  Force-restart failed (attempt $attempt): $_"
            }
            if (-not $tiProc) {
                Start-Sleep -Milliseconds 500
                continue
            }
        }

        $winlogonProc = Get-Process -Name "winlogon" -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $winlogonProc) {
            Write-Warn "winlogon.exe not found (attempt $attempt) — cannot escalate to SYSTEM"
            Start-Sleep -Milliseconds 500
            continue
        }

        Clear-LastPInvokeError
        $hWinlogon = [WUB.TIHelper]::OpenProcess([WUB.TIHelper]::PROCESS_QUERY_INFORMATION, $false, $winlogonProc.Id)
        if ($hWinlogon -eq [IntPtr]::Zero) {
            $hWinlogon = [WUB.TIHelper]::OpenProcess([WUB.TIHelper]::PROCESS_QUERY_LIMITED_INFORMATION, $false, $winlogonProc.Id)
        }
        if ($hWinlogon -eq [IntPtr]::Zero) {
            $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
            Write-Warn "OpenProcess(winlogon) failed (attempt $attempt) — error $e"
            Start-Sleep -Milliseconds 500
            continue
        }

        $attemptSucceeded = $false
        try {
            $hSysToken = [IntPtr]::Zero
            $sysAccess = [WUB.TIHelper]::TOKEN_DUPLICATE -bor [WUB.TIHelper]::TOKEN_QUERY -bor [WUB.TIHelper]::TOKEN_IMPERSONATE
            Clear-LastPInvokeError
            if (-not [WUB.TIHelper]::OpenProcessToken($hWinlogon, $sysAccess, [ref]$hSysToken)) {
                Clear-LastPInvokeError
                [WUB.TIHelper]::OpenProcessToken($hWinlogon, [WUB.TIHelper]::TOKEN_ALL_ACCESS, [ref]$hSysToken) | Out-Null
            }
            if ($hSysToken -eq [IntPtr]::Zero) {
                $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                Write-Warn "OpenProcessToken(winlogon/SYSTEM) failed (attempt $attempt) — error $e"
                Start-Sleep -Milliseconds 500
                continue
            }

            try {
                $hSysImpToken = [IntPtr]::Zero
                Clear-LastPInvokeError
                [WUB.TIHelper]::DuplicateTokenEx(
                    $hSysToken,
                    [WUB.TIHelper]::TOKEN_ALL_ACCESS,
                    [IntPtr]::Zero,
                    [WUB.TIHelper]::SecurityImpersonation,
                    [WUB.TIHelper]::TokenImpersonation,
                    [ref]$hSysImpToken) | Out-Null
                if ($hSysImpToken -eq [IntPtr]::Zero) {
                    $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                    Write-Warn "DuplicateTokenEx(SYSTEM) failed (attempt $attempt) — error $e"
                    continue
                }

                try {
                    if (-not [WUB.TIHelper]::ImpersonateLoggedOnUser($hSysImpToken)) {
                        $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                        Write-Warn "ImpersonateLoggedOnUser(SYSTEM) failed (attempt $attempt) — error $e"
                        continue
                    }

                    $hProc = [WUB.TIHelper]::OpenProcess([WUB.TIHelper]::PROCESS_QUERY_INFORMATION, $false, $tiProc.Id)
                    if ($hProc -eq [IntPtr]::Zero) {
                        $hProc = [WUB.TIHelper]::OpenProcess([WUB.TIHelper]::PROCESS_QUERY_LIMITED_INFORMATION, $false, $tiProc.Id)
                    }
                    if ($hProc -eq [IntPtr]::Zero) {
                        $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                        Write-Warn "OpenProcess(TrustedInstaller) failed as SYSTEM (attempt $attempt) — error $e"
                        [WUB.TIHelper]::RevertToSelf() | Out-Null
                        continue
                    }

                    try {
                        $hTIToken = [IntPtr]::Zero
                        $tiAccess = [WUB.TIHelper]::TOKEN_ALL_ACCESS
                        Clear-LastPInvokeError
                        if (-not [WUB.TIHelper]::OpenProcessToken($hProc, $tiAccess, [ref]$hTIToken)) {
                            $tiAccess = [WUB.TIHelper]::TOKEN_DUPLICATE -bor [WUB.TIHelper]::TOKEN_QUERY -bor [WUB.TIHelper]::TOKEN_IMPERSONATE
                            Clear-LastPInvokeError
                            [WUB.TIHelper]::OpenProcessToken($hProc, $tiAccess, [ref]$hTIToken) | Out-Null
                        }
                        if ($hTIToken -eq [IntPtr]::Zero) {
                            $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                            Write-Warn "OpenProcessToken(TrustedInstaller) failed as SYSTEM (attempt $attempt) — error $e"
                            [WUB.TIHelper]::RevertToSelf() | Out-Null
                            continue
                        }

                        try {
                            $hImpToken = [IntPtr]::Zero
                            Clear-LastPInvokeError
                            [WUB.TIHelper]::DuplicateTokenEx(
                                $hTIToken,
                                [WUB.TIHelper]::TOKEN_ALL_ACCESS,
                                [IntPtr]::Zero,
                                [WUB.TIHelper]::SecurityImpersonation,
                                [WUB.TIHelper]::TokenImpersonation,
                                [ref]$hImpToken) | Out-Null
                            if ($hImpToken -eq [IntPtr]::Zero) {
                                $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                                Write-Warn "DuplicateTokenEx(TrustedInstaller) failed (attempt $attempt) — error $e"
                                [WUB.TIHelper]::RevertToSelf() | Out-Null
                                continue
                            }

                            try {
                                [WUB.TIHelper]::RevertToSelf() | Out-Null
                                if (-not [WUB.TIHelper]::ImpersonateLoggedOnUser($hImpToken)) {
                                    $e = [System.Runtime.InteropServices.Marshal]::GetLastWin32Error()
                                    Write-Warn "ImpersonateLoggedOnUser(TrustedInstaller) failed (attempt $attempt) — error $e"
                                    continue
                                }
                                try {
                                    Enable-RegistryPrivileges
                                    & $Action
                                    $attemptSucceeded = $true
                                    return $true
                                } finally {
                                    [WUB.TIHelper]::RevertToSelf() | Out-Null
                                }
                            } finally {
                                [WUB.TIHelper]::CloseHandle($hImpToken) | Out-Null
                            }
                        } finally {
                            [WUB.TIHelper]::CloseHandle($hTIToken) | Out-Null
                        }
                    } finally {
                        [WUB.TIHelper]::CloseHandle($hProc) | Out-Null
                        if (-not $attemptSucceeded) {
                            [WUB.TIHelper]::RevertToSelf() | Out-Null
                        }
                    }

                } finally {
                    [WUB.TIHelper]::CloseHandle($hSysImpToken) | Out-Null
                }
            } finally {
                [WUB.TIHelper]::CloseHandle($hSysToken) | Out-Null
            }
        } finally {
            [WUB.TIHelper]::CloseHandle($hWinlogon) | Out-Null
        }
    } 

    Write-Warn "All $maxAttempts TrustedInstaller impersonation attempts failed"
    return $false
}

function Set-TaskXmlEnabled {
    param(
        [string]$TaskFilePath,
        [bool]$Enabled
    )
    if (-not (Test-Path $TaskFilePath)) { return $false }
    try {
        $xmlDoc = New-Object System.Xml.XmlDocument
        $xmlDoc.PreserveWhitespace = $true
        $xmlDoc.Load($TaskFilePath)

        $nsMgr = New-Object System.Xml.XmlNamespaceManager($xmlDoc.NameTable)
        $nsUri = $xmlDoc.DocumentElement.NamespaceURI
        $enabledNode = $null
        if ($nsUri) {
            $nsMgr.AddNamespace("t", $nsUri)
            $enabledNode = $xmlDoc.SelectSingleNode("//t:Settings/t:Enabled", $nsMgr)
            if (-not $enabledNode) {
                $settingsNode = $xmlDoc.SelectSingleNode("//t:Settings", $nsMgr)
                if ($settingsNode) {
                    $enabledNode = $xmlDoc.CreateElement("Enabled", $nsUri)
                    $settingsNode.AppendChild($enabledNode) | Out-Null
                }
            }
        } else {
            $enabledNode = $xmlDoc.SelectSingleNode("//Settings/Enabled")
        }

        $targetVal = if ($Enabled) { "true" } else { "false" }
        if ($enabledNode) {
            if ($enabledNode.InnerText -eq $targetVal) { return $true }
            $enabledNode.InnerText = $targetVal
            $sw = New-Object System.IO.StreamWriter($TaskFilePath, $false, [System.Text.Encoding]::Unicode)
            try {
                $xmlDoc.Save($sw)
            } finally {
                $sw.Close()
            }
            return $true
        }
    } catch { }
    return $false
}

function Test-TaskFileDeny {
    param([string]$TaskPath)  
    $fp = Join-Path "$env:SystemRoot\System32\Tasks" $TaskPath.TrimStart('\')
    if (-not (Test-Path $fp)) { return $false }
    try {
        $acl = Get-Acl $fp -ErrorAction Stop
        $hasSysDeny = $false
        $hasTiDeny  = $false
        foreach ($ace in $acl.Access) {
            if ($ace.AccessControlType -eq [System.Security.AccessControl.AccessControlType]::Deny) {
                $sidVal = ""
                try {
                    $sidVal = $ace.IdentityReference.Translate([System.Security.Principal.SecurityIdentifier]).Value
                } catch {
                    $sidVal = $ace.IdentityReference.Value
                }
                if ($sidVal -eq "S-1-5-18" -or $ace.IdentityReference.Value -match "SYSTEM|СИСТЕМА|S-1-5-18") { $hasSysDeny = $true }
                if ($sidVal -eq $script:TI_SID -or $ace.IdentityReference.Value -match "TrustedInstaller") { $hasTiDeny  = $true }
            }
        }
        return ($hasSysDeny -and $hasTiDeny)
    } catch { return $false }
}

function Ensure-TaskFileSystemDeny {
    param([string]$TaskPath)  

    $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $TaskPath.TrimStart('\')
    if (-not (Test-Path $taskFilePath)) { return $false }

    try {
        Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
        Enable-TokenPrivilege "SeRestorePrivilege"

        & takeown.exe /F $taskFilePath /A 2>&1 | Out-Null
        & icacls.exe  $taskFilePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
        & icacls.exe  $taskFilePath /grant "*S-1-5-18:(R)" 2>&1 | Out-Null

        & icacls.exe $taskFilePath /remove:d "*S-1-5-18"                  2>&1 | Out-Null
        & icacls.exe $taskFilePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

        Set-TaskXmlEnabled -TaskFilePath $taskFilePath -Enabled $false | Out-Null

        & icacls.exe $taskFilePath /deny "*S-1-5-18:(W,D,WDAC,WO)"                  2>&1 | Out-Null
        $out = & icacls.exe $taskFilePath /deny "NT SERVICE\TrustedInstaller:(W,D,WDAC,WO)" 2>&1
        return ($LASTEXITCODE -eq 0)
    } catch {
        return $false
    }
}


function Test-TaskFileSystemDeny {
    param([string]$TaskPath)
    return (Test-TaskFileDeny -TaskPath $TaskPath)
}


function Grant-RegistryKeyAccess {
    param([string]$KeyPath)   
    try {
        Enable-RegistryPrivileges

        $hKey = [WUB.RegAccess]::OpenWithBypass($KeyPath, [WUB.RegAccess]::KEY_ALL_ACCESS)
        if ($hKey -ne [IntPtr]::Zero) {
            $sddl    = $script:ALLOW_SDDL
            $siFlags = [WUB.RegAccess]::OWNER_SECURITY_INFORMATION -bor `
                       [WUB.RegAccess]::DACL_SECURITY_INFORMATION
            $ok = [WUB.RegAccess]::SetSddl($hKey, $sddl, $siFlags)
            [WUB.RegAccess]::RegCloseKey($hKey) | Out-Null
            if ($ok) { return $true }
        }

        try {
            $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey(
                $KeyPath,
                [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree,
                [System.Security.AccessControl.RegistryRights]::TakeOwnership)
            if ($key) {
                $admins = ([System.Security.Principal.SecurityIdentifier]"S-1-5-32-544").Translate([System.Security.Principal.NTAccount])
                $acl = $key.GetAccessControl([System.Security.AccessControl.AccessControlSections]::None)
                $acl.SetOwner($admins); $key.SetAccessControl($acl); $key.Close()
                $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey(
                    $KeyPath,
                    [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree,
                    [System.Security.AccessControl.RegistryRights]::ChangePermissions)
                $acl2 = $key.GetAccessControl()
                $rule = New-Object System.Security.AccessControl.RegistryAccessRule(
                    $admins,
                    [System.Security.AccessControl.RegistryRights]::FullControl,
                    ([System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor
                     [System.Security.AccessControl.InheritanceFlags]::ObjectInherit),
                    [System.Security.AccessControl.PropagationFlags]::None,
                    [System.Security.AccessControl.AccessControlType]::Allow)
                $acl2.SetAccessRule($rule); $key.SetAccessControl($acl2); $key.Close()
                return $true
            }
        } catch { }
    } catch {
    }

    Write-Warn "Attempting TrustedInstaller token impersonation for key: $KeyPath"
    $script:tiOk = $false
    $tiRan = Invoke-AsTrustedInstaller {
        $sddl    = $script:ALLOW_SDDL
        $siFlags = [WUB.TIHelper]::OWNER_SECURITY_INFORMATION -bor [WUB.TIHelper]::DACL_SECURITY_INFORMATION
        $script:tiOk = [WUB.TIHelper]::ApplySddl($KeyPath, $sddl, $siFlags)
    }
    if ($tiRan -and $script:tiOk) {
        Write-Success "TrustedInstaller impersonation succeeded — Admins now own: $KeyPath"
        return $true
    }
    Write-Warn "TrustedInstaller impersonation did not succeed for: $KeyPath"
    return $false
}

function Add-RegistrySystemDeny {
    param(
        [string]$KeyPath,
        [string]$ExtraServiceSid = ""
    )

    $denySddl = $script:DENY_SDDL
    if ($ExtraServiceSid -ne "") {
        $denySddl += "(D;OICI;$($script:REG_DENY_MASK);;;$ExtraServiceSid)"
    }

    $siFlags   = [WUB.RegAccess]::OWNER_SECURITY_INFORMATION -bor `
                 [WUB.RegAccess]::DACL_SECURITY_INFORMATION

    try {
        Enable-RegistryPrivileges
        $hKey = [WUB.RegAccess]::OpenWithBypass($KeyPath, [WUB.RegAccess]::KEY_ALL_ACCESS)
        if ($hKey -ne [IntPtr]::Zero) {
            $ok = [WUB.RegAccess]::SetSddl($hKey, $denySddl, $siFlags)
            [WUB.RegAccess]::RegCloseKey($hKey) | Out-Null
            if ($ok) { return $true }
        }
    } catch { }

    try {
        $granted = Grant-RegistryKeyAccess -KeyPath $KeyPath
        if ($granted) {
            Enable-RegistryPrivileges
            $hKey2 = [WUB.RegAccess]::OpenWithBypass($KeyPath, [WUB.RegAccess]::KEY_ALL_ACCESS)
            if ($hKey2 -ne [IntPtr]::Zero) {
                $ok2 = [WUB.RegAccess]::SetSddl($hKey2, $denySddl, $siFlags)
                [WUB.RegAccess]::RegCloseKey($hKey2) | Out-Null
                if ($ok2) { return $true }
            }
        }
    } catch { }

    $script:tiDenyOk = $false
    try {
        $capturedSddl = $denySddl   
        $tiRan = Invoke-AsTrustedInstaller {
            $tiSiFlags = [WUB.TIHelper]::OWNER_SECURITY_INFORMATION -bor `
                         [WUB.TIHelper]::DACL_SECURITY_INFORMATION
            $script:tiDenyOk = [WUB.TIHelper]::ApplySddl($KeyPath, $capturedSddl, $tiSiFlags)
        }
        if ($tiRan -and $script:tiDenyOk) { return $true }
    } catch { }

    return $false
}


function Test-RegistrySystemDeny {
    param([string]$KeyPath)
    try {
        $acl = Get-Acl -Path ("Registry::HKEY_LOCAL_MACHINE\" + $KeyPath) -ErrorAction Stop
        $sddl = $acl.Sddl
        $sysDenied = $sddl -match '\(D;[^)]*;;;SY\)'
        $tiEscaped = [regex]::Escape($script:TI_SID)
        $tiDenied  = $sddl -match "\(D;[^)]*;;;$tiEscaped\)"
        return ($sysDenied -and $tiDenied)
    } catch {
        return $false
    }
}


function Remove-RegistrySystemDeny {
    param([string]$KeyPath)

    $allowSddl = $script:ALLOW_SDDL   
    $siFlags   = [WUB.RegAccess]::OWNER_SECURITY_INFORMATION -bor `
                 [WUB.RegAccess]::DACL_SECURITY_INFORMATION

    try {
        Enable-RegistryPrivileges
        $hKey = [WUB.RegAccess]::OpenWithBypass($KeyPath, [WUB.RegAccess]::KEY_ALL_ACCESS)
        if ($hKey -ne [IntPtr]::Zero) {
            $ok = [WUB.RegAccess]::SetSddl($hKey, $allowSddl, $siFlags)
            [WUB.RegAccess]::RegCloseKey($hKey) | Out-Null
            if ($ok) { return $true }
        }
    } catch { }

    try {
        $granted = Grant-RegistryKeyAccess -KeyPath $KeyPath
        if ($granted) {
            Enable-RegistryPrivileges
            $hKey2 = [WUB.RegAccess]::OpenWithBypass($KeyPath, [WUB.RegAccess]::KEY_ALL_ACCESS)
            if ($hKey2 -ne [IntPtr]::Zero) {
                $ok2 = [WUB.RegAccess]::SetSddl($hKey2, $allowSddl, $siFlags)
                [WUB.RegAccess]::RegCloseKey($hKey2) | Out-Null
                if ($ok2) { return $true }
            }
        }
    } catch { }

    $script:tiRemOk = $false
    try {
        $tiRan = Invoke-AsTrustedInstaller {
            $tiSiFlags = [WUB.TIHelper]::OWNER_SECURITY_INFORMATION -bor `
                         [WUB.TIHelper]::DACL_SECURITY_INFORMATION
            $script:tiRemOk = [WUB.TIHelper]::ApplySddl($KeyPath, $script:ALLOW_SDDL, $tiSiFlags)
        }
        if ($tiRan -and $script:tiRemOk) { return $true }
    } catch { }

    return $false
}

$script:TI_SID = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"

# Запрет только ЗАПИСИ для разделов реестра: DC=KEY_SET_VALUE(0x2), LC=KEY_CREATE_SUB_KEY(0x4),
# WP=KEY_CREATE_LINK(0x20) + SD/WD/WO = 0x000D0026. Буквы SW(0x8)/LO(0x80) нельзя использовать:
# для реестра SW = KEY_ENUMERATE_SUB_KEYS, и запрет на него ломает открытие с KEY_READ у SYSTEM —
# services.exe перестаёт видеть службу после перезагрузки, а службы не читают политики.
$script:REG_DENY_MASK = "DCLCWPSDWDWO"

$script:DENY_SDDL  = "O:BAD:PAI" +
                     "(D;OICI;$($script:REG_DENY_MASK);;;SY)" +
                     "(D;OICI;$($script:REG_DENY_MASK);;;$script:TI_SID)" +
                     "(D;OICI;$($script:REG_DENY_MASK);;;LS)" +
                     "(D;OICI;$($script:REG_DENY_MASK);;;NS)" +
                     "(A;OICI;KRWDWO;;;BA)" +
                     "(A;OICI;KR;;;SY)" +
                     "(A;OICI;KR;;;BU)" +
                     "(A;OICI;KR;;;LS)" +
                     "(A;OICI;KR;;;NS)" +
                     "(A;OICI;KR;;;AC)"
$script:ALLOW_SDDL = "O:BAD:PAI(A;OICI;KA;;;BA)(A;OICI;KA;;;SY)(A;OICI;KR;;;BU)(A;OICI;KR;;;LS)(A;OICI;KR;;;NS)(A;OICI;KR;;;AC)"

# Дескриптор службы для записи в реестр (Services\<svc>\Security\Security). SCM сам дописывает
# владельца при sc sdset, а при прямой записи в реестр его нужно указать: у штатных служб там
# всегда O:SYG:SY, а дескриптор без владельца/группы проверка доступа отвергает (ошибка 1338).
# Обобщённые права (GA) в ACE службы ядро не раскрывает — заменяем их на SERVICE_ALL_ACCESS.
function ConvertTo-RegistryServiceSddl {
    param([string]$Sddl)
    $s = $Sddl -replace '\(([AD]);([^;]*);GA;', '($1;$2;CCDCLCSWRPWPDTLOCRSDRCWDWO;'
    $dIdx = $s.IndexOf('D:')
    if ($dIdx -lt 0) { return $s }
    if ($s -match '^O:') { return $s }
    return "O:SYG:SY" + $s.Substring($dIdx)
}

function Get-ServiceSid {
    param([string]$ServiceName)
    $bytes = [Text.Encoding]::Unicode.GetBytes($ServiceName.ToUpper())
    $sha1  = [Security.Cryptography.SHA1]::Create()
    $hash  = $sha1.ComputeHash($bytes)
    $sha1.Dispose()
    $rids  = New-Object UInt32[] 5
    [Buffer]::BlockCopy($hash, 0, $rids, 0, 20)
    return "S-1-5-80-{0}-{1}-{2}-{3}-{4}" -f $rids[0],$rids[1],$rids[2],$rids[3],$rids[4]
}

$script:SvcSids = @{
    wuauserv     = Get-ServiceSid "wuauserv"
    BITS         = Get-ServiceSid "BITS"
    WaaSMedicSvc = Get-ServiceSid "WaaSMedicSvc"
    UsoSvc       = Get-ServiceSid "UsoSvc"
    DoSvc        = Get-ServiceSid "DoSvc"
}

$script:SvcDaclBackupKey = "HKLM:\SOFTWARE\WUBlocker\ServiceSDDL"

$script:TriggerBackupKey = "HKLM:\SOFTWARE\WUBlocker\TriggerBackup"
$script:FailureBackupKey = "HKLM:\SOFTWARE\WUBlocker\FailureBackup"

function Export-RegistrySubtree {
    param([string]$PSPath)  
    try {
        if (-not (Test-Path $PSPath)) { return $null }
        $tmpFile = [IO.Path]::GetTempFileName()
        $regPath = $PSPath -replace '^HKLM:\\', 'HKLM\'
        $r = & reg.exe export $regPath $tmpFile /y 2>&1
        if ($LASTEXITCODE -eq 0 -and (Test-Path $tmpFile)) {
            $content = Get-Content $tmpFile -Raw -ErrorAction Stop
            Remove-Item $tmpFile -Force -ErrorAction SilentlyContinue
            return $content
        }
        Remove-Item $tmpFile -Force -ErrorAction SilentlyContinue
    } catch {}
    return $null
}

function Remove-ServiceTriggerInfo {
    param([string]$ServiceName)

    if (-not (Test-Path $script:TriggerBackupKey)) {
        try { New-Item -Path $script:TriggerBackupKey -Force | Out-Null } catch {}
    }

    $allPaths = Get-AllControlSetPaths -ServiceName $ServiceName
    $backupDone = $false

    foreach ($relPath in $allPaths) {
        $triggerPath = "HKLM:\$relPath\TriggerInfo"
        if (-not (Test-Path $triggerPath)) { continue }

        try {
            Enable-RegistryPrivileges
            Remove-RegistrySystemDeny -KeyPath $relPath | Out-Null
            Remove-RegistrySystemDeny -KeyPath "$relPath\TriggerInfo" | Out-Null
            $subKeys = Get-ChildItem -Path $triggerPath -ErrorAction SilentlyContinue
            foreach ($sk in $subKeys) {
                Remove-RegistrySystemDeny -KeyPath "$relPath\TriggerInfo\$($sk.PSChildName)" | Out-Null
            }
        } catch {}

        if (-not $backupDone) {
            $export = Export-RegistrySubtree -PSPath $triggerPath
            if ($export) {
                try {
                    New-ItemProperty -Path $script:TriggerBackupKey -Name $ServiceName -Value $export -PropertyType String -Force | Out-Null
                    $backupDone = $true
                } catch {}
            }
        }

        # Без резервной копии триггеры не удаляем: Enable не смог бы их вернуть.
        # Блокировка держится и без этого шага (Start=4, DACL службы, запреты в реестре).
        $haveBackup = $false
        try { $haveBackup = [bool](Get-ItemProperty -Path $script:TriggerBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}
        if (-not $haveBackup) {
            Write-Warn "  TriggerInfo backup failed — triggers kept: $relPath\TriggerInfo"
            continue
        }

        try {
            Remove-Item -Path $triggerPath -Recurse -Force -ErrorAction Stop
            Write-Success "  Deleted TriggerInfo subkey: $relPath\TriggerInfo"
        } catch {
            $regRelPath = $relPath -replace '\\', '\'
            & reg.exe delete "HKLM\$regRelPath\TriggerInfo" /f 2>&1 | Out-Null
            if ($LASTEXITCODE -eq 0) {
                Write-Success "  Deleted TriggerInfo (reg.exe): $relPath\TriggerInfo"
            } else {
                $script:tiDelOk = $false
                $captured = "$relPath\TriggerInfo"
                Invoke-AsTrustedInstaller {
                    try {
                        Remove-Item -Path "HKLM:\$captured" -Recurse -Force -ErrorAction Stop
                        $script:tiDelOk = $true
                    } catch {
                        & reg.exe delete "HKLM\$($captured -replace '\\','\')" /f 2>&1 | Out-Null
                        $script:tiDelOk = ($LASTEXITCODE -eq 0)
                    }
                } | Out-Null
                if ($script:tiDelOk) {
                    Write-Success "  Deleted TriggerInfo (TI): $relPath\TriggerInfo"
                } else {
                    Write-Warn   "  Could not delete TriggerInfo: $relPath\TriggerInfo"
                }
            }
        }
    }

    $hasTriggerBackup = $false
    try { $hasTriggerBackup = [bool](Get-ItemProperty -Path $script:TriggerBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}
    if ($hasTriggerBackup) {
        $r = & sc.exe triggerinfo $ServiceName delete 2>&1
        if ($LASTEXITCODE -eq 0) {
            Write-Success "  Cleared SCM triggers (sc triggerinfo delete): $ServiceName"
        }
    }
}

function Restore-ServiceTriggerInfo {
    param([string]$ServiceName)
    $export = $null
    try { $export = (Get-ItemProperty -Path $script:TriggerBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}
    if (-not $export) { return }

    $tmpBase = [IO.Path]::GetTempFileName()
    $tmpFile = $tmpBase + ".reg"
    Remove-Item $tmpBase -Force -ErrorAction SilentlyContinue
    try {
        Set-Content -Path $tmpFile -Value $export -Encoding Unicode -Force
        $r = & reg.exe import $tmpFile 2>&1
        if ($LASTEXITCODE -eq 0) {
            Write-Success "  Restored TriggerInfo from backup: $ServiceName"
            Remove-ItemProperty -Path $script:TriggerBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue
        } else {
            Write-Warn "  Could not restore TriggerInfo: $ServiceName"
        }
    } catch {
        Write-Warn "  TriggerInfo restore failed: $ServiceName — $_"
    } finally {
        Remove-Item $tmpFile -Force -ErrorAction SilentlyContinue
    }
}

# FailureActions (SERVICE_FAILURE_ACTIONS в реестре): +0 resetPeriod, +12 cActions, +16 смещение массива,
# далее пары {Type, Delay}. «Нейтральное» значение — нет действий или все Type=0 (так пишет
# sc failure ... actions= "///" и эта функция); такое значение нельзя считать исходным.
function Test-FailureActionsNeutral {
    param([byte[]]$Fa)
    if (-not $Fa -or $Fa.Length -lt 20) { return $true }
    $count = [BitConverter]::ToInt32($Fa, 12)
    if ($count -le 0) { return $true }
    $off = [BitConverter]::ToInt32($Fa, 16)
    if ($off -lt 20) { $off = 20 }
    for ($i = 0; $i -lt $count -and ($off + 8 * $i + 4) -le $Fa.Length; $i++) {
        if ([BitConverter]::ToInt32($Fa, $off + 8 * $i) -ne 0) { return $false }
    }
    return $true
}

# Штатные действия восстановления: из манифеста WaaS (<failureActions>), иначе — значения
# из манифестов Windows 11 26100/26200. Возвращает готовый двоичный FailureActions или $null.
function Get-DefaultFailureActions {
    param([string]$ServiceName)
    $reset = $null; $actions = @()
    $waasDir = "$env:SystemRoot\WaaS\Services"
    if (Test-Path $waasDir) {
        $files = @(Get-ChildItem -Path $waasDir -Filter "*.xml$($script:UpfcBackupSuffix)" -ErrorAction SilentlyContinue) +
                 @(Get-ChildItem -Path $waasDir -Filter "*.xml" -ErrorAction SilentlyContinue)
        foreach ($f in $files) {
            try {
                $txt = [System.IO.File]::ReadAllText($f.FullName)
                $nm = [regex]::Match($txt, '<serviceData\b[^>]*\bname\s*=\s*"([^"]+)"')
                if (-not $nm.Success -or $nm.Groups[1].Value -ne $ServiceName) { continue }
                $fm = [regex]::Match($txt, '<failureActions\b[^>]*\bresetPeriod\s*=\s*"(\d+)"[^>]*>(.*?)</failureActions>', 'Singleline')
                if (-not $fm.Success) { continue }
                $reset = [int]$fm.Groups[1].Value
                foreach ($am in [regex]::Matches($fm.Groups[2].Value, '<action\b[^>]*>')) {
                    $t = [regex]::Match($am.Value, '\btype\s*=\s*"([^"]+)"').Groups[1].Value
                    $d = [regex]::Match($am.Value, '\bdelay\s*=\s*"(\d+)"').Groups[1].Value
                    $code = switch ($t) { "restartService" { 1 } "reboot" { 2 } "runCommand" { 3 } default { 0 } }
                    $actions += ,@($code, $(if ($d) { [int]$d } else { 0 }))
                }
                break
            } catch {}
        }
    }
    if ($null -eq $reset -or $actions.Count -eq 0) {
        $table = @{
            wuauserv     = @(86400, @(@(1, 60000),  @(0, 0),      @(0, 0)))
            BITS         = @(86400, @(@(1, 60000),  @(1, 120000), @(0, 0)))
            DoSvc        = @(86400, @(@(1, 60000),  @(1, 60000),  @(0, 0)))
            UsoSvc       = @(86400, @(@(1, 120000), @(1, 300000), @(0, 0)))
            WaaSMedicSvc = @(900,   @(@(1, 120000), @(1, 300000), @(0, 0)))
        }
        if (-not $table.ContainsKey($ServiceName)) { return $null }
        $reset = $table[$ServiceName][0]; $actions = $table[$ServiceName][1]
    }
    $buf = New-Object byte[] (20 + 8 * $actions.Count)
    [BitConverter]::GetBytes([int]$reset).CopyTo($buf, 0)
    [BitConverter]::GetBytes([int]$actions.Count).CopyTo($buf, 12)
    [BitConverter]::GetBytes([int]20).CopyTo($buf, 16)
    for ($i = 0; $i -lt $actions.Count; $i++) {
        [BitConverter]::GetBytes([int]$actions[$i][0]).CopyTo($buf, 20 + 8 * $i)
        [BitConverter]::GetBytes([int]$actions[$i][1]).CopyTo($buf, 24 + 8 * $i)
    }
    return ,$buf
}

function Neutralize-ServiceRecovery {
    param([string]$ServiceName)

    if (-not (Test-Path $script:FailureBackupKey)) {
        try { New-Item -Path $script:FailureBackupKey -Force | Out-Null } catch {}
    }

    $allPaths = Get-AllControlSetPaths -ServiceName $ServiceName
    # Повторный Disable не должен затирать исходную копию уже нейтрализованными FailureActions;
    # «копия», которая сама нейтральна (старая версия скрипта), исходной не считается
    $backupDone = $false
    try {
        $oldB64 = (Get-ItemProperty -Path $script:FailureBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName
        if ($oldB64) { $backupDone = -not (Test-FailureActionsNeutral -Fa ([Convert]::FromBase64String($oldB64))) }
    } catch {}

    foreach ($relPath in $allPaths) {
        $psPath = "HKLM:\$relPath"
        if (-not (Test-Path $psPath)) { continue }

        if (-not $backupDone) {
            try {
                $fa = (Get-ItemProperty -Path $psPath -Name "FailureActions" -ErrorAction Stop).FailureActions
                if ($fa -and $fa.Length -gt 0 -and -not (Test-FailureActionsNeutral -Fa $fa)) {
                    $b64 = [Convert]::ToBase64String($fa)
                    New-ItemProperty -Path $script:FailureBackupKey -Name $ServiceName -Value $b64 -PropertyType String -Force | Out-Null
                    $backupDone = $true
                }
            } catch {}
        }

        $zeroFA = New-Object byte[] 36
        try {
            Set-ItemProperty -Path $psPath -Name "FailureActions" -Value $zeroFA -Type Binary -Force -ErrorAction Stop
        } catch {
            $capturedPath = $relPath
            Invoke-AsTrustedInstaller {
                [WUB.TIHelper]::SetRegistryBinary($capturedPath, "FailureActions", (New-Object byte[] 36)) | Out-Null
            } | Out-Null
        }

        try { Remove-ItemProperty -Path $psPath -Name "FailureCommand" -Force -ErrorAction SilentlyContinue } catch {}
    }

    & sc.exe failure $ServiceName reset= 0 actions= "///" 2>&1 | Out-Null
    & sc.exe failureflag $ServiceName 0 2>&1 | Out-Null

    Write-Success "  Neutralised recovery/FailureActions: $ServiceName"
}

function Restore-ServiceRecovery {
    param([string]$ServiceName)
    $fa = $null; $src = "backup"
    try {
        $b64 = (Get-ItemProperty -Path $script:FailureBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName
        if ($b64) { $fa = [Convert]::FromBase64String($b64) }
    } catch {}
    if ($fa -and (Test-FailureActionsNeutral -Fa $fa)) { $fa = $null }

    if (-not $fa) {
        # Нет настоящей копии: возвращаем штатные действия, только если сейчас они нейтрализованы
        $cur = (Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName" -Name "FailureActions" -ErrorAction SilentlyContinue).FailureActions
        if (-not (Test-FailureActionsNeutral -Fa $cur)) {
            Remove-ItemProperty -Path $script:FailureBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue
            return
        }
        $fa = Get-DefaultFailureActions -ServiceName $ServiceName
        $src = "Windows defaults"
        if (-not $fa) { return }
    }

    $allOk = $true
    foreach ($csPath in (Get-AllControlSetPaths -ServiceName $ServiceName)) {
        try {
            Set-ItemProperty -Path "HKLM:\$csPath" -Name "FailureActions" -Value $fa -Type Binary -Force -ErrorAction Stop
        } catch {
            if (-not [WUB.TIHelper]::SetRegistryBinary($csPath, "FailureActions", $fa)) { $allOk = $false }
        }
    }
    if ($allOk) {
        Write-Success "  Restored FailureActions ($src): $ServiceName"
        Remove-ItemProperty -Path $script:FailureBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue
    } else {
        Write-Warn "  FailureActions restore failed: $ServiceName"
    }
}

$script:WaaSMedicBackupSuffix = ".wublocker.bak"

function Harden-WaaSMedicBinaries {
    Write-Status "Hardening WaaSMedicSvc binaries (rename + deny)..."

    $sys32 = "$env:SystemRoot\System32"
    $targets = @(
        "$sys32\WaaSMedicSvc.dll",
        "$sys32\WaaSMedic.exe",
        "$sys32\WaaSMedicAgent.exe",
        "$sys32\WaaSMedicCapsule.dll",
        "$sys32\WaaSMedicPS.dll"
    )

    foreach ($filePath in $targets) {
        $bakPath = $filePath + $script:WaaSMedicBackupSuffix
        if (-not (Test-Path $filePath)) {
            if (Test-Path $bakPath) {
                & icacls.exe $bakPath /deny "*S-1-5-18:(F)" 2>&1 | Out-Null
                & icacls.exe $bakPath /deny "NT SERVICE\TrustedInstaller:(F)" 2>&1 | Out-Null
            }
            continue
        }

        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $filePath /A 2>&1 | Out-Null
            & icacls.exe $filePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
            & icacls.exe $filePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
            & icacls.exe $filePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

            if (Test-Path $bakPath) {
                # Оба файла есть — значит, обновление или sfc вернули свежий файл. Старую копию
                # заменяем свежей, иначе Restore вернёт в System32 устаревшую версию.
                & icacls.exe $bakPath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
                & icacls.exe $bakPath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $bakPath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
                Remove-Item -Path $bakPath -Force -ErrorAction Stop
            }
            Rename-Item -Path $filePath -NewName (Split-Path $bakPath -Leaf) -Force -ErrorAction Stop
            Write-Success "  Renamed: $(Split-Path $filePath -Leaf) → $(Split-Path $bakPath -Leaf)"

            if (Test-Path $bakPath) {
                & icacls.exe $bakPath /deny "*S-1-5-18:(F)" 2>&1 | Out-Null
                & icacls.exe $bakPath /deny "NT SERVICE\TrustedInstaller:(F)" 2>&1 | Out-Null
                Write-Success "  Deny ACL applied: $(Split-Path $bakPath -Leaf)"
            }
        } catch {
            Write-Warn "  Could not harden $(Split-Path $filePath -Leaf): $_"
            try {
                if (Test-Path $filePath) {
                    & icacls.exe $filePath /deny "*S-1-5-18:(F)" 2>&1 | Out-Null
                    & icacls.exe $filePath /deny "NT SERVICE\TrustedInstaller:(F)" 2>&1 | Out-Null
                    Write-Success "  In-place deny ACL applied: $(Split-Path $filePath -Leaf)"
                }
            } catch {
                Write-Warn "  In-place deny also failed: $(Split-Path $filePath -Leaf)"
            }
        }
    }
}

function Restore-WaaSMedicBinaries {
    Write-Status "Restoring WaaSMedicSvc binaries..."

    $sys32 = "$env:SystemRoot\System32"
    $targets = @(
        "$sys32\WaaSMedicSvc.dll",
        "$sys32\WaaSMedic.exe",
        "$sys32\WaaSMedicAgent.exe",
        "$sys32\WaaSMedicCapsule.dll",
        "$sys32\WaaSMedicPS.dll"
    )

    foreach ($filePath in $targets) {
        $bakPath = $filePath + $script:WaaSMedicBackupSuffix
        if (-not (Test-Path $bakPath)) {
            if (Test-Path $filePath) {
                & icacls.exe $filePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $filePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
            }
            continue
        }

        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $bakPath /A 2>&1 | Out-Null
            & icacls.exe $bakPath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
            & icacls.exe $bakPath /remove:d "*S-1-5-18" 2>&1 | Out-Null
            & icacls.exe $bakPath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

            if (-not (Test-Path $filePath)) {
                Rename-Item -Path $bakPath -NewName (Split-Path $filePath -Leaf) -Force -ErrorAction Stop
                Write-Success "  Restored: $(Split-Path $filePath -Leaf)"
            } else {
                Remove-Item -Path $bakPath -Force -ErrorAction SilentlyContinue
                & icacls.exe $filePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $filePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
                Write-Success "  Original already present, removed backup: $(Split-Path $bakPath -Leaf)"
            }
        } catch {
            Write-Warn "  Could not restore $(Split-Path $filePath -Leaf): $_"
        }
    }
}

function Set-WaaSMedicImagePathNull {
    Write-Status "Nullifying WaaSMedicSvc ImagePath across all ControlSets..."

    $csPath = "HKLM:\SYSTEM\CurrentControlSet\Services\WaaSMedicSvc"
    if (Test-Path $csPath) {
        try {
            $origImgPath = (Get-ItemProperty -Path $csPath -Name "ImagePath" -ErrorAction Stop).ImagePath
            if ($origImgPath -and $origImgPath -ne "" -and $origImgPath -notmatch "WUBlockerNullified") {
                $backupKey = "HKLM:\SOFTWARE\WUBlocker"
                if (-not (Test-Path $backupKey)) { New-Item -Path $backupKey -Force | Out-Null }
                Set-ItemProperty -Path $backupKey -Name "WaaSMedicImagePathBackup" -Value $origImgPath -Type String -Force
            }
        } catch {}
    }

    $allPaths = Get-AllControlSetPaths -ServiceName "WaaSMedicSvc"
    foreach ($path in $allPaths) {
        $label = ($path -split '\\')[1]
        $nullPath = "%SystemRoot%\System32\svchost.exe -k WUBlockerNullified"
        try {
            Set-ItemProperty -Path "HKLM:\$path" -Name "ImagePath" -Value $nullPath -Type ExpandString -Force -ErrorAction SilentlyContinue
        } catch {}
        $capturedPath = $path
        $capturedNull = $nullPath
        try {
            Invoke-AsTrustedInstaller {
                $hklm = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Default')
                $sk = $hklm.OpenSubKey(($capturedPath), $true)
                if ($sk) { $sk.SetValue("ImagePath", $capturedNull, 'ExpandString'); $sk.Close() }
                $hklm.Close()
            } | Out-Null
        } catch {}
        Write-Success "  [$label] ImagePath nullified: WaaSMedicSvc"
    }
}

function Restore-WaaSMedicImagePath {
    Write-Status "Restoring WaaSMedicSvc ImagePath..."
    $backupKey = "HKLM:\SOFTWARE\WUBlocker"
    $origImgPath = $null
    try {
        $origImgPath = (Get-ItemProperty -Path $backupKey -Name "WaaSMedicImagePathBackup" -ErrorAction Stop).WaaSMedicImagePathBackup
    } catch {}

    if (-not $origImgPath) {
        $origImgPath = "%SystemRoot%\system32\svchost.exe -k wusvcs -p"
        Write-Warn "  No ImagePath backup found, using default: $origImgPath"
    }

    $allPaths = Get-AllControlSetPaths -ServiceName "WaaSMedicSvc"
    $allOk = $true
    foreach ($path in $allPaths) {
        $label = ($path -split '\\')[1]
        try {
            Set-ItemProperty -Path "HKLM:\$path" -Name "ImagePath" -Value $origImgPath -Type ExpandString -Force -ErrorAction Stop
        } catch {
            $capturedPath = $path
            $capturedImg  = $origImgPath
            try {
                Invoke-AsTrustedInstaller {
                    $hklm = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Default')
                    $sk = $hklm.OpenSubKey(($capturedPath), $true)
                    if ($sk) { $sk.SetValue("ImagePath", $capturedImg, 'ExpandString'); $sk.Close() }
                    $hklm.Close()
                } | Out-Null
            } catch {}
        }
        $now = (Get-ItemProperty -Path "HKLM:\$path" -Name "ImagePath" -ErrorAction SilentlyContinue).ImagePath
        if ($now -match "WUBlockerNullified") {
            $allOk = $false
            Write-Warn "  [$label] ImagePath still nullified: WaaSMedicSvc"
        } else {
            Write-Success "  [$label] ImagePath restored: WaaSMedicSvc"
        }
    }

    # Резервную копию удаляем только после успешного восстановления во всех ControlSet
    if ($allOk) {
        try { Remove-ItemProperty -Path $backupKey -Name "WaaSMedicImagePathBackup" -Force -ErrorAction SilentlyContinue } catch {}
    }
}

$script:UpfcBackupSuffix = ".wublocker.bak"

# Манифесты в WaaS\Services — жёсткие ссылки на файлы хранилища компонентов WinSxS и хранятся
# в UTF-16 LE с BOM. Запись «на месте» испортила бы копию в WinSxS, а WriteAllText без кодировки
# пересохранил бы файл в UTF-8 при объявленном encoding="utf-16". Поэтому сначала удаляем
# только это имя ссылки (WinSxS и .wublocker.bak не трогаются), затем пишем новый файл в исходной кодировке.
function Write-WaaSXmlPreservingEncoding {
    param([string]$Path, [string]$Text, [byte[]]$OriginalBytes)
    $enc = New-Object System.Text.UTF8Encoding($false)
    if ($OriginalBytes -and $OriginalBytes.Length -ge 2 -and $OriginalBytes[0] -eq 0xFF -and $OriginalBytes[1] -eq 0xFE) {
        $enc = New-Object System.Text.UnicodeEncoding($false, $true)
    } elseif ($OriginalBytes -and $OriginalBytes.Length -ge 2 -and $OriginalBytes[0] -eq 0xFE -and $OriginalBytes[1] -eq 0xFF) {
        $enc = New-Object System.Text.UnicodeEncoding($true, $true)
    } elseif ($OriginalBytes -and $OriginalBytes.Length -ge 3 -and $OriginalBytes[0] -eq 0xEF -and $OriginalBytes[1] -eq 0xBB -and $OriginalBytes[2] -eq 0xBF) {
        $enc = New-Object System.Text.UTF8Encoding($true)
    }
    [System.IO.File]::Delete($Path)
    [System.IO.File]::WriteAllText($Path, $Text, $enc)
}

function Harden-UpfcAndWaaSXml {
    Write-Status "Hardening upfc.exe + SIHClient.exe (rename + deny)..."

    $sys32 = "$env:SystemRoot\System32"
    $upfcTargets = @(
        "$sys32\upfc.exe",
        "$sys32\SIHClient.exe"
    )

    foreach ($filePath in $upfcTargets) {
        if (-not (Test-Path $filePath)) {
            $bakTest = $filePath + $script:UpfcBackupSuffix
            if (Test-Path $bakTest) {
                & icacls.exe $bakTest /deny "*S-1-5-18:(F)" 2>&1 | Out-Null
                & icacls.exe $bakTest /deny "NT SERVICE\TrustedInstaller:(F)" 2>&1 | Out-Null
                Write-Success "  Already hardened: $(Split-Path $filePath -Leaf)"
            } else {
                Write-Warn "  Not found (skipped): $(Split-Path $filePath -Leaf)"
            }
            continue
        }

        $bakPath = $filePath + $script:UpfcBackupSuffix
        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $filePath /A 2>&1 | Out-Null
            & icacls.exe $filePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
            & icacls.exe $filePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
            & icacls.exe $filePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

            if (Test-Path $bakPath) {
                # Свежий файл после обновления/sfc заменяет устаревшую копию (см. Harden-WaaSMedicBinaries)
                & icacls.exe $bakPath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
                & icacls.exe $bakPath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $bakPath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
                Remove-Item -Path $bakPath -Force -ErrorAction Stop
            }
            Rename-Item -Path $filePath -NewName (Split-Path $bakPath -Leaf) -Force -ErrorAction Stop
            Write-Success "  Renamed: $(Split-Path $filePath -Leaf) → $(Split-Path $bakPath -Leaf)"

            if (Test-Path $bakPath) {
                & icacls.exe $bakPath /deny "*S-1-5-18:(F)" 2>&1 | Out-Null
                & icacls.exe $bakPath /deny "NT SERVICE\TrustedInstaller:(F)" 2>&1 | Out-Null
                Write-Success "  Deny ACL applied: $(Split-Path $bakPath -Leaf)"
            }
        } catch {
            Write-Warn "  Could not rename $(Split-Path $filePath -Leaf): $_ — applying in-place deny"
            try {
                if (Test-Path $filePath) {
                    & icacls.exe $filePath /deny "*S-1-5-18:(F)" 2>&1 | Out-Null
                    & icacls.exe $filePath /deny "NT SERVICE\TrustedInstaller:(F)" 2>&1 | Out-Null
                    Write-Success "  In-place deny ACL applied: $(Split-Path $filePath -Leaf)"
                }
            } catch {
                Write-Warn "  In-place deny also failed: $(Split-Path $filePath -Leaf)"
            }
        }
    }

    Write-Status "Patching WaaS XML service definitions to declare disabled state..."

    $waasDir = "$env:SystemRoot\WaaS\Services"
    if (Test-Path $waasDir) {
        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $waasDir /R /D Y /A 2>&1 | Out-Null
            & icacls.exe $waasDir /grant "*S-1-5-32-544:(OI)(CI)(F)" /T 2>&1 | Out-Null
            & icacls.exe $waasDir /remove:d "*S-1-5-18" /T 2>&1 | Out-Null
            & icacls.exe $waasDir /remove:d "NT SERVICE\TrustedInstaller" /T 2>&1 | Out-Null
        } catch {}

        $xmlFiles = Get-ChildItem -Path $waasDir -Filter "*.xml" -ErrorAction SilentlyContinue
        foreach ($xmlFile in $xmlFiles) {
            $capturedXmlPath = $xmlFile.FullName
            $capturedBakPath = $xmlFile.FullName + $script:UpfcBackupSuffix

            $adminOk = $false
            try {
                Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
                Enable-TokenPrivilege "SeRestorePrivilege"
                & takeown.exe /F $capturedXmlPath /A 2>&1 | Out-Null
                & icacls.exe $capturedXmlPath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
                & icacls.exe $capturedXmlPath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $capturedXmlPath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

                $origBytes = [System.IO.File]::ReadAllBytes($capturedXmlPath)
                $content = [System.IO.File]::ReadAllText($capturedXmlPath)
                $modified = $false

                if (-not (Test-Path $capturedBakPath)) {
                    [System.IO.File]::Copy($capturedXmlPath, $capturedBakPath, $false) 2>$null
                }

                if ($content -match 'start\s*=\s*"(demand|auto|delayedAuto)"') {
                    $content = $content -replace 'start\s*=\s*"(demand|auto|delayedAuto)"', 'start="disabled"'
                    $modified = $true
                }
                if ($content -match '<enabled>\s*true\s*</enabled>') {
                    $content = $content -replace '<enabled>\s*true\s*</enabled>', '<enabled>false</enabled>'
                    $modified = $true
                }

                if ($modified) {
                    Write-WaaSXmlPreservingEncoding -Path $capturedXmlPath -Text $content -OriginalBytes $origBytes
                    Write-Success "  Patched XML (admin): $($xmlFile.Name)"
                    $adminOk = $true
                } else {
                    Write-Success "  XML already patched: $($xmlFile.Name)"
                    $adminOk = $true
                }
            } catch {
                Write-Warn "  Admin-level XML patch failed for $($xmlFile.Name): $_ — escalating to TI"
            }

            if (-not $adminOk) {
                try {
                    $script:tiXmlOk = $false
                    Invoke-AsTrustedInstaller {
                        try {
                            $cntBytes = [System.IO.File]::ReadAllBytes($capturedXmlPath)
                            $cnt = [System.IO.File]::ReadAllText($capturedXmlPath)

                            if (-not [System.IO.File]::Exists($capturedBakPath)) {
                                [System.IO.File]::Copy($capturedXmlPath, $capturedBakPath, $false)
                            }

                            $mod = $false
                            if ($cnt -match 'start\s*=\s*"(demand|auto|delayedAuto)"') {
                                $cnt = $cnt -replace 'start\s*=\s*"(demand|auto|delayedAuto)"', 'start="disabled"'
                                $mod = $true
                            }
                            if ($cnt -match '<enabled>\s*true\s*</enabled>') {
                                $cnt = $cnt -replace '<enabled>\s*true\s*</enabled>', '<enabled>false</enabled>'
                                $mod = $true
                            }
                            if ($mod) {
                                Write-WaaSXmlPreservingEncoding -Path $capturedXmlPath -Text $cnt -OriginalBytes $cntBytes
                            }
                            $script:tiXmlOk = $true
                        } catch { }
                    } | Out-Null
                    if ($script:tiXmlOk) {
                        Write-Success "  Patched XML (TI): $($xmlFile.Name)"
                    } else {
                        Write-Warn "  TI XML patch returned false for $($xmlFile.Name)"
                    }
                } catch {
                    Write-Warn "  TI XML patch failed for $($xmlFile.Name): $_"
                }
            }
        }

        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $waasDir /A 2>&1 | Out-Null
            & icacls.exe $waasDir /grant "*S-1-5-32-544:(OI)(CI)(F)" /T 2>&1 | Out-Null
            & icacls.exe $waasDir /deny "*S-1-5-18:(OI)(CI)(W,D)" 2>&1 | Out-Null
            & icacls.exe $waasDir /deny "NT SERVICE\TrustedInstaller:(OI)(CI)(W,D)" 2>&1 | Out-Null
            Write-Success "  Deny write ACL on WaaS\Services folder applied"
        } catch {
            Write-Warn "  Could not deny write on WaaS\Services folder"
        }
    } else {
        Write-Warn "  WaaS\Services directory not found (may not exist on this build)"
    }
}

function Restore-UpfcAndWaaSXml {
    Write-Status "Restoring upfc.exe + SIHClient.exe..."

    $sys32 = "$env:SystemRoot\System32"
    $upfcTargets = @(
        "$sys32\upfc.exe",
        "$sys32\SIHClient.exe"
    )

    foreach ($filePath in $upfcTargets) {
        $bakPath = $filePath + $script:UpfcBackupSuffix
        if (-not (Test-Path $bakPath)) {
            if (Test-Path $filePath) {
                & icacls.exe $filePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $filePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
            }
            continue
        }

        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $bakPath /A 2>&1 | Out-Null
            & icacls.exe $bakPath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
            & icacls.exe $bakPath /remove:d "*S-1-5-18" 2>&1 | Out-Null
            & icacls.exe $bakPath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

            if (-not (Test-Path $filePath)) {
                Rename-Item -Path $bakPath -NewName (Split-Path $filePath -Leaf) -Force -ErrorAction Stop
                Write-Success "  Restored: $(Split-Path $filePath -Leaf)"
            } else {
                Remove-Item -Path $bakPath -Force -ErrorAction SilentlyContinue
                & icacls.exe $filePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $filePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
                Write-Success "  Original already present, removed backup: $(Split-Path $bakPath -Leaf)"
            }
        } catch {
            Write-Warn "  Could not restore $(Split-Path $filePath -Leaf): $_"
        }
    }

    Write-Status "Restoring WaaS XML service definitions..."
    $waasDir = "$env:SystemRoot\WaaS\Services"
    if (Test-Path $waasDir) {
        try {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            Enable-TokenPrivilege "SeRestorePrivilege"
            & takeown.exe /F $waasDir /R /D Y /A 2>&1 | Out-Null
            & icacls.exe $waasDir /grant "*S-1-5-32-544:(OI)(CI)(F)" /T 2>&1 | Out-Null
            & icacls.exe $waasDir /remove:d "*S-1-5-18" /T 2>&1 | Out-Null
            & icacls.exe $waasDir /remove:d "NT SERVICE\TrustedInstaller" /T 2>&1 | Out-Null
        } catch {}

        $bakFiles = Get-ChildItem -Path $waasDir -Filter "*$($script:UpfcBackupSuffix)" -ErrorAction SilentlyContinue
        foreach ($bakFile in $bakFiles) {
            $origPath = $bakFile.FullName -replace [regex]::Escape($script:UpfcBackupSuffix), ''
            $capturedBak  = $bakFile.FullName
            $capturedOrig = $origPath

            $restored = $false
            try {
                Copy-Item -Path $capturedBak -Destination $capturedOrig -Force -ErrorAction Stop
                Remove-Item -Path $capturedBak -Force -ErrorAction SilentlyContinue
                Write-Success "  Restored XML: $(Split-Path $origPath -Leaf)"
                $restored = $true
            } catch {}

            if (-not $restored) {
                try {
                    $script:tiRestXmlOk = $false
                    Invoke-AsTrustedInstaller {
                        try {
                            [System.IO.File]::Copy($capturedBak, $capturedOrig, $true)
                            [System.IO.File]::Delete($capturedBak)
                            $script:tiRestXmlOk = $true
                        } catch { }
                    } | Out-Null
                    if ($script:tiRestXmlOk) {
                        Write-Success "  Restored XML (TI): $(Split-Path $origPath -Leaf)"
                    } else {
                        Write-Warn "  Could not restore XML $(Split-Path $origPath -Leaf)"
                    }
                } catch {
                    Write-Warn "  Could not restore XML $(Split-Path $origPath -Leaf): $_"
                }
            }
        }
    }
}

function Get-ServiceSddl {
    param([string]$ServiceName)
    try {
        $output = & sc.exe sdshow $ServiceName 2>&1
        $sddlLine = ($output | Where-Object {
            $_ -ne $null -and $_.Trim() -ne "" -and
            $_ -notmatch '^\[SC\]' -and
            $_ -notmatch '^SERVICE_NAME' -and
            $_ -notmatch '^DESCRIPTION' -and
            ($_ -match 'D:\(' -or $_ -match 'D:P\(' -or $_ -match 'D:AI\(' -or $_ -match 'D:PAI\(' -or $_ -match '^D:')
        }) | Select-Object -Last 1
        if (-not $sddlLine) {
            $sddlLine = ($output | Where-Object { $_.Trim() -ne "" -and $_ -notmatch '^\[SC\]' -and $_ -notmatch 'SUCCESS' }) | Select-Object -Last 1
        }
        if ($sddlLine) { return $sddlLine.Trim() } else { return "" }
    } catch { return "" }
}

function Lock-ServiceDacl {
    param([string]$ServiceName, [string]$ExtraSid = "")

    if (-not (Test-Path $script:SvcDaclBackupKey)) {
        try { New-Item -Path $script:SvcDaclBackupKey -Force | Out-Null } catch {}
    }

    $alreadySaved = $false
    try { $alreadySaved = $null -ne (Get-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}
    if (-not $alreadySaved) {
        $existingSddl = Get-ServiceSddl -ServiceName $ServiceName
        if (-not ($existingSddl -and $existingSddl -match 'D:')) {
            $svcRegPath  = "SYSTEM\CurrentControlSet\Services\$ServiceName"
            $existingSddl = [WUB.TIHelper]::ReadServiceSddl($svcRegPath)
        }
        if ($existingSddl -and $existingSddl -match 'D:' -and $existingSddl -notmatch '\(D;;DCRPWPWDWO;;;SY\)') {
            try { New-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -Value $existingSddl -PropertyType String -Force | Out-Null } catch {}
        }
    }
    $savedSddl = try { (Get-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -ErrorAction SilentlyContinue).$ServiceName } catch { "" }
    if (-not $savedSddl) { $savedSddl = Get-ServiceSddl -ServiceName $ServiceName }

    $dr       = "DCRPWPWDWO"
    $denyAces = "(D;;$dr;;;SY)(D;;$dr;;;$($script:TI_SID))(D;;$dr;;;LS)(D;;$dr;;;NS)"
    if ($ExtraSid -ne "") { $denyAces += "(D;;$dr;;;$ExtraSid)" }

    if ($savedSddl -match '\(D;;DCRPWPWDWO;;;SY\)') {
        $newSddl = $savedSddl
    } elseif ($savedSddl -match '^(O:[^D]*)(D:(?:P|AI|PAI|NO_ACCESS_CONTROL)?)\(') {
        $newSddl = "$($Matches[1])$($Matches[2])$denyAces" + ($savedSddl -replace '^O:[^D]*D:(?:P|AI|PAI|NO_ACCESS_CONTROL)?', '')
    } elseif ($savedSddl -match '^(D:(?:P|AI|PAI|NO_ACCESS_CONTROL)?)\(') {
        $newSddl = "$($Matches[1])$denyAces" + ($savedSddl -replace '^D:(?:P|AI|PAI|NO_ACCESS_CONTROL)?', '')
    } elseif ($savedSddl -and $savedSddl -match 'D:') {
        $newSddl = $savedSddl -replace '(D:(?:P|AI|PAI|NO_ACCESS_CONTROL)?)', "`$1$denyAces"
    } else {
        $newSddl = "D:$denyAces(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)"
    }

    $r = & sc.exe sdset $ServiceName $newSddl 2>&1
    if ($LASTEXITCODE -eq 0) {
        Write-Success "Locked service DACL via sc sdset: $ServiceName"

        $sdBytesL1 = [WUB.TIHelper]::SddlToBytes((ConvertTo-RegistryServiceSddl $newSddl))
        if ($sdBytesL1) {
            $svcRegPathL1   = "SYSTEM\CurrentControlSet\Services\$ServiceName\Security"
            $capturedBytesL1 = $sdBytesL1
            $capturedRegL1   = $svcRegPathL1
            try {
                if (-not (Test-Path "HKLM:\$svcRegPathL1")) { New-Item -Path "HKLM:\$svcRegPathL1" -Force -ErrorAction SilentlyContinue | Out-Null }
                Set-ItemProperty -Path "HKLM:\$svcRegPathL1" -Name "Security" -Value $sdBytesL1 -Type Binary -Force -ErrorAction SilentlyContinue
            } catch { }
            try {
                Invoke-AsTrustedInstaller {
                    [WUB.TIHelper]::SetRegistryBinary($capturedRegL1, "Security", $capturedBytesL1) | Out-Null
                } | Out-Null
            } catch { }
        }
        return $true
    }

    $script:tiSdOk = $false
    $capturedSddl2 = $newSddl
    $capturedSvc2  = $ServiceName
    try {
        $tiRan = Invoke-AsTrustedInstaller {
            $script:tiSdOk = [WUB.TIHelper]::SetServiceDacl($capturedSvc2, $capturedSddl2)
        }
        if ($tiRan -and $script:tiSdOk) {
            Write-Success "Locked service DACL via SetServiceObjectSecurity (TI): $ServiceName"
            return $true
        }
    } catch {}

    $sdBytes = [WUB.TIHelper]::SddlToBytes((ConvertTo-RegistryServiceSddl $newSddl))
    if ($sdBytes) {
        $svcRegPath = "SYSTEM\CurrentControlSet\Services\$ServiceName\Security"

        try {
            if (-not (Test-Path "HKLM:\$svcRegPath")) { New-Item -Path "HKLM:\$svcRegPath" -Force -ErrorAction Stop | Out-Null }
            Set-ItemProperty -Path "HKLM:\$svcRegPath" -Name "Security" -Value $sdBytes -Type Binary -Force -ErrorAction Stop
            Write-Success "Locked service Security value (Admin registry): $ServiceName"
            return $true
        } catch {}

        $script:tiOk = $false
        $capturedBytes   = $sdBytes
        $capturedRegPath = $svcRegPath
        try {
            $tiRan2 = Invoke-AsTrustedInstaller {
                $script:tiOk = [WUB.TIHelper]::SetRegistryBinary($capturedRegPath, "Security", $capturedBytes)
            }
            if ($tiRan2 -and $script:tiOk) {
                Write-Success "Locked service Security value (TI registry): $ServiceName"
                return $true
            }
        } catch {}
    } else {
        Write-Warn "  SddlToBytes failed for $ServiceName — SDDL may be malformed"
    }

    Write-Warn "  All lock methods failed for $ServiceName — registry+file denies still active"
    return $false
}

# Штатный дескриптор службы: сначала из манифеста WaaS (оригинал .wublocker.bak или сам .xml),
# иначе — значения из манифестов Windows 11 26100/26200. Владелец/группа (O:/G:) отбрасываются — sc sdset их не принимает.
function Get-DefaultServiceSddl {
    param([string]$ServiceName)
    $waasDir = "$env:SystemRoot\WaaS\Services"
    if (Test-Path $waasDir) {
        $files = @(Get-ChildItem -Path $waasDir -Filter "*.xml$($script:UpfcBackupSuffix)" -ErrorAction SilentlyContinue) +
                 @(Get-ChildItem -Path $waasDir -Filter "*.xml" -ErrorAction SilentlyContinue)
        foreach ($f in $files) {
            try {
                $txt = [System.IO.File]::ReadAllText($f.FullName)
                # В манифестах служба объявлена как <serviceData ... name="wuauserv">
                $nameMatch = [regex]::Match($txt, '<serviceData\b[^>]*\bname\s*=\s*"([^"]+)"')
                if (-not $nameMatch.Success -or $nameMatch.Groups[1].Value -ne $ServiceName) { continue }
                $sdMatch = [regex]::Match($txt, 'securityDescriptorDefinition[^>]*\bsddl\s*=\s*"([^"]+)"')
                if ($sdMatch.Success) {
                    $sd = $sdMatch.Groups[1].Value -replace '\(([AD]);([^;]*);GA;', '($1;$2;CCDCLCSWRPWPDTLOCRSDRCWDWO;'
                    $dIdx = $sd.IndexOf('D:')
                    if ($dIdx -ge 0) { return $sd.Substring($dIdx) }
                }
            } catch {}
        }
    }
    $wuLike = "D:(A;;CCLCSWRPLORC;;;AU)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)S:(AU;FA;CCDCLCSWRPWPDTLOSDRCWDWO;;;WD)"
    $defaults = @{
        wuauserv     = $wuLike
        UsoSvc       = $wuLike
        WaaSMedicSvc = $wuLike
        BITS         = "D:(A;CI;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)S:(AU;SAFA;WDWO;;;BA)"
        DoSvc        = "D:(A;;0x0002009D;;;AU)(A;;0x000F01FF;;;BA)(A;;0x000F01FF;;;SY)(A;;0x00020022;;;S-1-5-80-3055155277-3816794035-3994065555-2874236192-2193176987)S:(AU;FA;0x000F01FF;;;WD)"
    }
    if ($defaults.ContainsKey($ServiceName)) { return $defaults[$ServiceName] }
    return "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)"
}

function Unlock-ServiceDacl {
    param([string]$ServiceName)
    $savedSddl = $null
    try { $savedSddl = (Get-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}

    $ourDenyPattern = '\(D;;DCRPWPWDWO;;;SY\)'
    if ($savedSddl -and ($savedSddl -match $ourDenyPattern)) {
        Write-Warn "  Saved SDDL for $ServiceName appears to be a LOCKED descriptor — ignoring backup"
        $savedSddl = $null
    }

    if (-not $savedSddl) {
        # Без резервной копии не трогаем DACL службы, которую никто не блокировал
        if (-not (Test-ServiceDaclLocked -ServiceName $ServiceName)) {
            Write-Status "  Service DACL is not locked, nothing to restore: $ServiceName"
            return $true
        }
        $savedSddl = Get-DefaultServiceSddl -ServiceName $ServiceName
        Write-Warn "  No saved SDDL for $ServiceName — restoring the Windows default descriptor"
    }

    $sdBytes = [WUB.TIHelper]::SddlToBytes((ConvertTo-RegistryServiceSddl $savedSddl))
    if ($sdBytes) {
        foreach ($csPath in (Get-AllControlSetPaths -ServiceName $ServiceName)) {
            $secSubPath = "$csPath\Security"
            try {
                if (-not (Test-Path "HKLM:\$secSubPath")) { New-Item -Path "HKLM:\$secSubPath" -Force -ErrorAction SilentlyContinue | Out-Null }
                Set-ItemProperty -Path "HKLM:\$secSubPath" -Name "Security" -Value $sdBytes -Type Binary -Force -ErrorAction SilentlyContinue
            } catch {}
            [WUB.TIHelper]::SetRegistryBinary($secSubPath, "Security", $sdBytes) | Out-Null
        }
    }

    $r = & sc.exe sdset $ServiceName $savedSddl 2>&1
    if ($LASTEXITCODE -eq 0) {
        Write-Success "Restored service DACL via sc sdset: $ServiceName"
        Start-Sleep -Milliseconds 150
        if (-not (Test-ServiceDaclLocked -ServiceName $ServiceName)) {
            try { Remove-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue } catch {}
            return $true
        }
        Write-Warn "  DACL still appears locked after sc sdset — escalating to TrustedInstaller"
    }

    if ($sdBytes) {
        $svcRegPath = "SYSTEM\CurrentControlSet\Services\$ServiceName\Security"
        try {
            if (-not (Test-Path "HKLM:\$svcRegPath")) { New-Item -Path "HKLM:\$svcRegPath" -Force -ErrorAction Stop | Out-Null }
            Set-ItemProperty -Path "HKLM:\$svcRegPath" -Name "Security" -Value $sdBytes -Type Binary -Force -ErrorAction Stop
            Write-Success "Restored service DACL via registry Security value (Admin): $ServiceName"
            Start-Sleep -Milliseconds 150
            if (-not (Test-ServiceDaclLocked -ServiceName $ServiceName)) {
                try { Remove-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue } catch {}
                return $true
            }
            Write-Warn "  DACL still appears locked after registry restore — escalating to TrustedInstaller"
        } catch {}

        $script:tiOk = $false
        $capturedBytes   = $sdBytes
        $capturedRegPath = $svcRegPath
        try {
            $tiRan = Invoke-AsTrustedInstaller {
                $script:tiOk = [WUB.TIHelper]::SetRegistryBinary($capturedRegPath, "Security", $capturedBytes)
            }
            if ($tiRan -and $script:tiOk) {
                Write-Success "Restored service DACL via registry Security value (TI): $ServiceName"
                Start-Sleep -Milliseconds 150
                if (-not (Test-ServiceDaclLocked -ServiceName $ServiceName)) {
                    try { Remove-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue } catch {}
                    return $true
                }
                Write-Warn "  DACL still appears locked after TI registry restore — escalating to SetServiceObjectSecurity"
            }
        } catch {}
    }

    try {
        $script:tiSdOk = $false
        $capturedSvc   = $ServiceName
        $capturedSddl  = $savedSddl
        $tiRan3 = Invoke-AsTrustedInstaller {
            $script:tiSdOk = [WUB.TIHelper]::SetServiceDacl($capturedSvc, $capturedSddl)
        }
        if ($tiRan3 -and $script:tiSdOk) {
            Write-Success "Restored service DACL via SetServiceObjectSecurity (TI): $ServiceName"
            try { Remove-ItemProperty -Path $script:SvcDaclBackupKey -Name $ServiceName -Force -ErrorAction SilentlyContinue } catch {}
            return $true
        }
    } catch {}

    Write-Warn "  sc sdset restore failed for $ServiceName — all methods exhausted"
    return $false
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

function Set-AllControlSetServiceDisabled {
    param([string]$ServiceName)
    $extraSid = if ($script:SvcSids.ContainsKey($ServiceName)) { $script:SvcSids[$ServiceName] } else { "" }

    $dr        = "DCRPWPWDWO"
    $svcDenyAces = "(D;;$dr;;;SY)(D;;$dr;;;$($script:TI_SID))(D;;$dr;;;LS)(D;;$dr;;;NS)"
    if ($extraSid -ne "") { $svcDenyAces += "(D;;$dr;;;$extraSid)" }
    $svcSecSddl = "D:$svcDenyAces(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)"
    $svcSecBytes = [WUB.TIHelper]::SddlToBytes((ConvertTo-RegistryServiceSddl $svcSecSddl))

    $allPaths  = Get-AllControlSetPaths -ServiceName $ServiceName
    foreach ($path in $allPaths) {
        $label = ($path -split '\\')[1]

        Remove-RegistrySystemDeny -KeyPath $path | Out-Null
        if (Test-Path "HKLM:\$path\Security") {
            Remove-RegistrySystemDeny -KeyPath "$path\Security" | Out-Null
        }

        try { Set-ItemProperty -Path "HKLM:\$path" -Name "Start" -Value 4 -Type DWord -Force -ErrorAction SilentlyContinue } catch {}
        [WUB.TIHelper]::SetRegistryDword($path, "Start", 4) | Out-Null

        try { Set-ItemProperty -Path "HKLM:\$path" -Name "DelayedAutoStart" -Value 0 -Type DWord -Force -ErrorAction SilentlyContinue } catch {}
        [WUB.TIHelper]::SetRegistryDword($path, "DelayedAutoStart", 0) | Out-Null

        if ($svcSecBytes) {
            $secSubPath = "$path\Security"
            try {
                if (-not (Test-Path "HKLM:\$secSubPath")) { New-Item -Path "HKLM:\$secSubPath" -Force -ErrorAction SilentlyContinue | Out-Null }
                Set-ItemProperty -Path "HKLM:\$secSubPath" -Name "Security" -Value $svcSecBytes -Type Binary -Force -ErrorAction SilentlyContinue
            } catch {}
            $capturedBytes = $svcSecBytes
            $capturedPath  = $secSubPath
            try {
                Invoke-AsTrustedInstaller {
                    [WUB.TIHelper]::SetRegistryBinary($capturedPath, "Security", $capturedBytes) | Out-Null
                } | Out-Null
            } catch {}
        }

        $triggerPath = "HKLM:\$path\TriggerInfo"
        # Триггеры удаляем только при наличии резервной копии (см. Remove-ServiceTriggerInfo)
        $hasTrigBak = $false
        try { $hasTrigBak = [bool](Get-ItemProperty -Path $script:TriggerBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}
        if ($hasTrigBak -and (Test-Path $triggerPath)) {
            try { Remove-RegistrySystemDeny -KeyPath "$path\TriggerInfo" | Out-Null } catch {}
            try {
                $subKeys = (Get-Item -Path $triggerPath -ErrorAction SilentlyContinue).GetSubKeyNames()
                foreach ($sk in $subKeys) {
                    Remove-RegistrySystemDeny -KeyPath "$path\TriggerInfo\$sk" | Out-Null
                }
            } catch {}
            try { Remove-Item -Path $triggerPath -Recurse -Force -ErrorAction SilentlyContinue } catch {}
            $regRelPath = $path -replace '\\', '\'
            & reg.exe delete "HKLM\$regRelPath\TriggerInfo" /f 2>&1 | Out-Null
        }

        $ok = Add-RegistrySystemDeny -KeyPath $path -ExtraServiceSid $extraSid
        if ($ok) {
            Write-Success "  [$label] Start=4, DelayedAutoStart=0, Security locked, DENY applied: $ServiceName"
        } else {
            Write-Warn   "  [$label] Start=4 written but DENY failed: $ServiceName"
        }
    }
}

function Remove-AllControlSetServiceDeny {
    param([string]$ServiceName)
    $allPaths = Get-AllControlSetPaths -ServiceName $ServiceName
    foreach ($path in $allPaths) {
        $label = ($path -split '\\')[1]
        $ok = Remove-RegistrySystemDeny -KeyPath $path
        if (Test-Path "HKLM:\$path\Security") {
            Remove-RegistrySystemDeny -KeyPath "$path\Security" | Out-Null
        }
        if (Test-Path "HKLM:\$path\TriggerInfo") {
            Remove-RegistrySystemDeny -KeyPath "$path\TriggerInfo" | Out-Null
            try {
                $subKeys = (Get-Item -Path "HKLM:\$path\TriggerInfo" -ErrorAction SilentlyContinue).GetSubKeyNames()
                foreach ($sk in $subKeys) {
                    Remove-RegistrySystemDeny -KeyPath "$path\TriggerInfo\$sk" | Out-Null
                }
            } catch {}
        }
        if ($ok) {
            Write-Success "  [$label] DENY removed: $ServiceName"
        } else {
            Write-Warn   "  [$label] DENY remove failed (may not have been set): $ServiceName"
        }
    }
}

$UpdateServices = @(
    "wuauserv",      
    "UsoSvc",        
    "BITS",          
    "WaaSMedicSvc",  
    "DoSvc"          
)

$OptionalServices = @(
    "uhssvc"         
)

function Set-ServiceStartType {
    param(
        [string]$ServiceName,
        [string]$ScMode,    
        [int]   $RegValue   
    )

    $relativeRegPath = "SYSTEM\CurrentControlSet\Services\$ServiceName"
    $psRegPath       = "HKLM:\$relativeRegPath"

    $result = sc.exe config $ServiceName start= $ScMode 2>&1
    if ($LASTEXITCODE -eq 0) {
        if ($RegValue -eq 4) {
            $extraSid = if ($script:SvcSids.ContainsKey($ServiceName)) { $script:SvcSids[$ServiceName] } else { "" }
            $denyOk = Add-RegistrySystemDeny -KeyPath $relativeRegPath -ExtraServiceSid $extraSid
            if ($denyOk) { return @{ ok=$true; method="sc+deny" } }
        }
        return @{ ok=$true; method="sc" }
    }

    # 1060 — службы нет в базе SCM (раздел реестра был заблокирован при загрузке); 1338 — испорченный
    # дескриптор службы (записан без владельца старой версией): в обоих случаях пишем Start в реестр
    if ($result -match "access is denied|1072|1060|1338|5\b") {
        if (Test-Path $psRegPath) {
            try {
                Set-ItemProperty -Path $psRegPath -Name "Start" -Value $RegValue `
                    -Type DWord -Force -ErrorAction Stop

                if ($RegValue -eq 4) {
                    $extraSid2 = if ($script:SvcSids.ContainsKey($ServiceName)) { $script:SvcSids[$ServiceName] } else { "" }
                    $denyOk = Add-RegistrySystemDeny -KeyPath $relativeRegPath -ExtraServiceSid $extraSid2
                    if ($denyOk) { return @{ ok=$true; method="registry+deny" } }
                }
                return @{ ok=$true; method="registry" }
            } catch { }

            Write-Warn "Attempting registry key ownership takeover for: $ServiceName"
            $owned = Grant-RegistryKeyAccess -KeyPath $relativeRegPath
            if ($owned) {
                try {
                    Set-ItemProperty -Path $psRegPath -Name "Start" -Value $RegValue `
                        -Type DWord -Force -ErrorAction Stop
                    if ($RegValue -eq 4) {
                        $extraSid3 = if ($script:SvcSids.ContainsKey($ServiceName)) { $script:SvcSids[$ServiceName] } else { "" }
                        $denied = Add-RegistrySystemDeny -KeyPath $relativeRegPath -ExtraServiceSid $extraSid3
                        if ($denied) {
                            return @{ ok=$true; method="registry-ownership+deny" }
                        }
                    }
                    return @{ ok=$true; method="registry-ownership" }
                } catch {
                    return @{ ok=$false; method="registry-ownership"; error=$_ }
                }
            }
            return @{ ok=$false; method="registry-ownership"; error="Ownership takeover failed for $ServiceName" }
        }
        return @{ ok=$false; method="registry"; error="Path not found: $psRegPath" }
    }

    Write-Warn "Attempting TrustedInstaller direct write for service: $ServiceName"
    $script:tiWriteOk = $false
    $capturedDenySddl = $script:DENY_SDDL
    $svcExtraSid = if ($script:SvcSids.ContainsKey($ServiceName)) { $script:SvcSids[$ServiceName] } else { "" }
    if ($svcExtraSid -ne "") { $capturedDenySddl += "(D;OICI;$($script:REG_DENY_MASK);;;$svcExtraSid)" }

    $tiRan2 = Invoke-AsTrustedInstaller {
        $wrote = [WUB.TIHelper]::SetRegistryDword($relativeRegPath, "Start", $RegValue)
        if ($wrote) {
            $siFlags = [WUB.TIHelper]::OWNER_SECURITY_INFORMATION -bor [WUB.TIHelper]::DACL_SECURITY_INFORMATION
            [WUB.TIHelper]::ApplySddl($relativeRegPath, $script:ALLOW_SDDL, $siFlags) | Out-Null
            if ($RegValue -eq 4) {
                [WUB.TIHelper]::ApplySddl($relativeRegPath, $capturedDenySddl, $siFlags) | Out-Null
            }
            $script:tiWriteOk = $true
        }
    }
    if ($tiRan2 -and $script:tiWriteOk) {
        return @{ ok=$true; method="TrustedInstaller-impersonation" }
    }

    return @{ ok=$false; method="all-methods-exhausted"; error="Could not set $ServiceName start type — even TI impersonation failed" }
}

function Stop-UpdateServices {
    Write-Status "Stopping Windows Update services..."
    foreach ($svc in ($UpdateServices + $OptionalServices)) {
        try {
            $service = Get-Service -Name $svc -ErrorAction SilentlyContinue
            if (-not $service) { continue }
            if ($service.Status -eq "Running") {
                Stop-Service -Name $svc -Force -ErrorAction Stop
                Write-Success "Stopped service: $svc"
            } else {
                Write-Status "Service already stopped: $svc"
            }
        } catch {
            Write-Warn "Could not stop service: $svc — $_"
        }
    }
    Write-Success "Stop pass complete."
}

function Disable-UpdateServices {
    Write-Status "Disabling Windows Update services..."
    foreach ($svc in ($UpdateServices + $OptionalServices)) {
        if (-not (Test-ServiceInstalled -ServiceName $svc)) {
            Write-Status "Service not present, skipping: $svc"
            continue
        }

        Save-ServiceStartBackup -ServiceName $svc

        Remove-AllControlSetServiceDeny -ServiceName $svc | Out-Null

        Write-Status "  Removing service triggers: $svc"
        Remove-ServiceTriggerInfo -ServiceName $svc

        Write-Status "  Neutralising recovery actions: $svc"
        Neutralize-ServiceRecovery -ServiceName $svc

        if ($svc -eq "WaaSMedicSvc") {
            Harden-WaaSMedicBinaries
            Set-WaaSMedicImagePathNull
        }

        $r = Set-ServiceStartType -ServiceName $svc -ScMode "disabled" -RegValue 4
        if ($r.ok) {
            Write-Success "Disabled service ($($r.method)): $svc"
        } else {
            Write-Warn "Failed to disable service [$($r.method)]: $svc — $($r.error)"
        }

        $extraSid = if ($script:SvcSids.ContainsKey($svc)) { $script:SvcSids[$svc] } else { "" }
        $daclOk = Lock-ServiceDacl -ServiceName $svc -ExtraSid $extraSid
        if (-not $daclOk) {
            Write-Warn "  Service DACL lock skipped/failed for: $svc (reg+file denies still active)"
        }

        Write-Status "  Hardening all ControlSet copies for: $svc"
        Set-AllControlSetServiceDisabled -ServiceName $svc
    }

    Harden-UpfcAndWaaSXml

    Write-Success "Disable pass complete."
}

# Служба считается установленной, если есть её раздел в реестре: после блокировки старой версией
# скрипта (запрет KEY_READ для SYSTEM) services.exe не загружает службу при старте, и Get-Service
# её не находит, хотя Start=4 и запреты в реестре на месте — их всё равно нужно снять.
function Test-ServiceInstalled {
    param([string]$ServiceName)
    if (Get-Service -Name $ServiceName -ErrorAction SilentlyContinue) { return $true }
    return (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName")
}

$script:ServicesMissingFromScm = @()
$script:StartBackupKey = "HKLM:\SOFTWARE\WUBlocker\StartBackup"

# Исходный тип запуска сохраняется один раз (пока служба не отключена), чтобы Enable вернул
# именно его, а не значение из таблицы. Формат значения: "Start,DelayedAutoStart".
function Save-ServiceStartBackup {
    param([string]$ServiceName)
    try {
        $existing = (Get-ItemProperty -Path $script:StartBackupKey -Name $ServiceName -ErrorAction SilentlyContinue).$ServiceName
        if ($existing) { return }
        $p = Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName" -ErrorAction Stop
        if ($null -eq $p.Start -or $p.Start -eq 4) { return }
        $delayed = if ($null -ne $p.DelayedAutoStart) { [int]$p.DelayedAutoStart } else { 0 }
        if (-not (Test-Path $script:StartBackupKey)) { New-Item -Path $script:StartBackupKey -Force | Out-Null }
        New-ItemProperty -Path $script:StartBackupKey -Name $ServiceName -Value ("{0},{1}" -f [int]$p.Start, $delayed) -PropertyType String -Force | Out-Null
    } catch {}
}

# Штатные типы запуска (манифесты %SystemRoot%\WaaS\services, Windows 11 26100/26200):
# UsoSvc — delayedAuto, wuauserv/BITS/DoSvc/WaaSMedicSvc — demand. В Windows 10 BITS и DoSvc — delayed-auto.
function Get-ServiceStartTarget {
    param([string]$ServiceName)
    $bak = $null
    try { $bak = (Get-ItemProperty -Path $script:StartBackupKey -Name $ServiceName -ErrorAction Stop).$ServiceName } catch {}
    if ($bak -match '^(\d+),(\d+)$') {
        $start = [int]$Matches[1]; $delayed = [int]$Matches[2]
        if ($start -ne 4) {
            $mode = switch ($start) { 2 { if ($delayed -eq 1) { "delayed-auto" } else { "auto" } } 3 { "demand" } 0 { "boot" } 1 { "system" } default { "demand" } }
            return @{ ScMode = $mode; RegValue = $start; Delayed = $delayed; FromBackup = $true }
        }
    }
    $isWin11 = ([Environment]::OSVersion.Version.Build -ge 22000)
    switch ($ServiceName) {
        "UsoSvc" { return @{ ScMode = "delayed-auto"; RegValue = 2; Delayed = 1; FromBackup = $false } }
        "uhssvc" { return @{ ScMode = "auto";         RegValue = 2; Delayed = 0; FromBackup = $false } }
        { $_ -in @("BITS", "DoSvc") } {
            if ($isWin11) { return @{ ScMode = "demand"; RegValue = 3; Delayed = 0; FromBackup = $false } }
            return @{ ScMode = "delayed-auto"; RegValue = 2; Delayed = 1; FromBackup = $false }
        }
        default  { return @{ ScMode = "demand";       RegValue = 3; Delayed = 0; FromBackup = $false } }
    }
}

function Enable-UpdateServices {
    Write-Status "Enabling Windows Update services..."

    $script:ServicesMissingFromScm = @()
    foreach ($svc in ($UpdateServices + $OptionalServices)) {
        if ((Test-ServiceInstalled -ServiceName $svc) -and -not (Get-Service -Name $svc -ErrorAction SilentlyContinue)) {
            $script:ServicesMissingFromScm += $svc
            Write-Warn "  $svc is not loaded by the Service Control Manager (registry was locked) — restoring via registry; a reboot is required"
        }
    }

    Write-Status "Step 0: Removing registry DENY from ALL ControlSets..."
    foreach ($svc in ($UpdateServices + $OptionalServices)) {
        if (-not (Test-ServiceInstalled -ServiceName $svc)) { continue }
        Remove-AllControlSetServiceDeny -ServiceName $svc
        $regPath = "SYSTEM\CurrentControlSet\Services\$svc"
        if (Test-Path "HKLM:\$regPath") {
            $removed = Remove-RegistrySystemDeny -KeyPath $regPath
            if ($removed) { Write-Success "  Removed SYSTEM/TI deny (CurrentControlSet): $svc" }
        }
    }

    Write-Status "Step 1: Reversing WaaSMedicSvc anti-resurrection hardening..."
    Restore-WaaSMedicBinaries
    Restore-WaaSMedicImagePath
    Restore-UpfcAndWaaSXml

    Write-Status "Step 2: Restoring service SCM DACLs (SC-deny removal)..."
    foreach ($svc in ($UpdateServices + $OptionalServices)) {
        if (-not (Test-ServiceInstalled -ServiceName $svc)) { continue }
        $unlocked = Unlock-ServiceDacl -ServiceName $svc
        if (-not $unlocked) {
            Write-Warn "  Could not restore DACL for $svc — attempting force via default SDDL"
        }
    }

    Write-Status "Step 3: Restoring service start types..."
    foreach ($svc in ($UpdateServices + $OptionalServices)) {
        if (-not (Test-ServiceInstalled -ServiceName $svc)) {
            Write-Status "Service not present, skipping: $svc"
            continue
        }

        Restore-ServiceTriggerInfo -ServiceName $svc
        Restore-ServiceRecovery -ServiceName $svc

        $cfg = Get-ServiceStartTarget -ServiceName $svc
        $r   = Set-ServiceStartType -ServiceName $svc -ScMode $cfg.ScMode -RegValue $cfg.RegValue
        $src = if ($cfg.FromBackup) { "original" } else { "Windows default" }
        if ($r.ok) {
            Write-Success "Enabled service ($($r.method)): $svc [$($cfg.ScMode), $src]"
        } else {
            Write-Warn "Failed to enable service [$($r.method)]: $svc — $($r.error)"
        }

        # Disable записал Start=4 и DelayedAutoStart=0 во все ControlSet — возвращаем во всех
        foreach ($csPath in (Get-AllControlSetPaths -ServiceName $svc)) {
            try { Set-ItemProperty -Path "HKLM:\$csPath" -Name "Start" -Value $cfg.RegValue -Type DWord -Force -ErrorAction Stop } catch {
                [WUB.TIHelper]::SetRegistryDword($csPath, "Start", $cfg.RegValue) | Out-Null
            }
            try { Set-ItemProperty -Path "HKLM:\$csPath" -Name "DelayedAutoStart" -Value $cfg.Delayed -Type DWord -Force -ErrorAction Stop } catch {
                [WUB.TIHelper]::SetRegistryDword($csPath, "DelayedAutoStart", $cfg.Delayed) | Out-Null
            }
        }
        if ($r.ok) {
            try { Remove-ItemProperty -Path $script:StartBackupKey -Name $svc -Force -ErrorAction SilentlyContinue } catch {}
        }
    }
    Write-Success "Enable pass complete."
}

function Set-UpdateRegistryBlock {
    Write-Status "Setting registry keys to block updates..."

    try {
        $sharedRegRelPaths = @(
            "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
            "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
            "SOFTWARE\Policies\Microsoft\WindowsStore",
            "SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update",
            "SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching",
            "SOFTWARE\Policies\Microsoft\Windows\DriverSearching",
            "SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
        )
        foreach ($relKey in $sharedRegRelPaths) {
            if (Test-Path "HKLM:\$relKey") {
                Remove-RegistrySystemDeny -KeyPath $relKey | Out-Null
            }
        }

        $wuPath = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate"
        $auPath = "$wuPath\AU"

        foreach ($p in @($wuPath, $auPath)) {
            if (!(Test-Path $p)) { New-Item -Path $p -Force | Out-Null }
        }

        @{
            NoAutoUpdate          = 1   
            AUOptions             = 1   
            UseWUServer           = 1   
            ScheduledInstallDay   = 0
            ScheduledInstallTime  = 0
        }.GetEnumerator() | ForEach-Object {
            New-ItemProperty -Path $auPath -Name $_.Key -Value $_.Value -PropertyType DWORD -Force | Out-Null
        }
        Write-Success "Set AU policy values (NoAutoUpdate, AUOptions, UseWUServer, schedule)"

        @{
            DisableWindowsUpdateAccess      = 1   
            ExcludeWUDriversInQualityUpdate = 1   
            SetDisableUXWUAccess            = 1   
            SetDisablePauseUpdates          = 1   
        }.GetEnumerator() | ForEach-Object {
            New-ItemProperty -Path $wuPath -Name $_.Key -Value $_.Value -PropertyType DWORD -Force | Out-Null
        }
        Write-Success "Set WindowsUpdate policy values"

        New-ItemProperty -Path $wuPath -Name "WUServer"       -Value "http://localhost" -PropertyType String -Force | Out-Null
        New-ItemProperty -Path $wuPath -Name "WUStatusServer" -Value "http://localhost" -PropertyType String -Force | Out-Null
        Write-Success "Set WSUS redirect → localhost"

        $storePath = "HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore"
        if (!(Test-Path $storePath)) { New-Item -Path $storePath -Force | Out-Null }
        New-ItemProperty -Path $storePath -Name "AutoDownload"          -Value 2 -PropertyType DWORD -Force | Out-Null
        New-ItemProperty -Path $storePath -Name "DisableOSUpgrade"      -Value 1 -PropertyType DWORD -Force | Out-Null
        Write-Success "Set WindowsStore AutoDownload = 2 (disabled)"

        $legacyAU = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update"
        if (!(Test-Path $legacyAU)) { New-Item -Path $legacyAU -Force | Out-Null }
        New-ItemProperty -Path $legacyAU -Name "AUOptions"    -Value 1 -PropertyType DWORD  -Force | Out-Null
        New-ItemProperty -Path $legacyAU -Name "IncludeRecommendedUpdates" -Value 0 -PropertyType DWORD -Force | Out-Null
        Write-Success "Set legacy AUOptions = 1"

        $driverSearchPath = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching"
        if (!(Test-Path $driverSearchPath)) { New-Item -Path $driverSearchPath -Force | Out-Null }
        New-ItemProperty -Path $driverSearchPath -Name "SearchOrderConfig"       -Value 0 -PropertyType DWORD -Force | Out-Null
        New-ItemProperty -Path $driverSearchPath -Name "DontSearchWindowsUpdate" -Value 1 -PropertyType DWORD -Force | Out-Null
        Write-Success "Set DriverSearching: SearchOrderConfig=0, DontSearchWindowsUpdate=1 (driver WU search blocked)"

        $driverPolicyPath = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"
        if (!(Test-Path $driverPolicyPath)) { New-Item -Path $driverPolicyPath -Force | Out-Null }
        New-ItemProperty -Path $driverPolicyPath -Name "DriverUpdateWizardWuSearchEnabled" -Value 0 -PropertyType DWORD -Force | Out-Null
        New-ItemProperty -Path $driverPolicyPath -Name "DontPromptForWindowsUpdate"        -Value 1 -PropertyType DWORD -Force | Out-Null
        Write-Success "Set DriverSearching policy: WizardWuSearch=0 (Device Manager WU search disabled), DontPrompt=1"

        $deviceMetaPath = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
        if (!(Test-Path $deviceMetaPath)) { New-Item -Path $deviceMetaPath -Force | Out-Null }
        New-ItemProperty -Path $deviceMetaPath -Name "PreventDeviceMetadataFromNetwork" -Value 1 -PropertyType DWORD -Force | Out-Null
        Write-Success "Set Device Metadata: PreventDeviceMetadataFromNetwork=1 (metadata blocked from network)"

        foreach ($relKey in $sharedRegRelPaths) {
            if (Test-Path "HKLM:\$relKey") {
                Add-RegistrySystemDeny -KeyPath $relKey | Out-Null
            }
        }
    } catch {
        Write-ErrorMsg "Failed to set registry blocks: $_"
        return
    }
    Write-Success "All registry blocks applied."
}

function Remove-UpdateRegistryBlock {
    Write-Status "Removing registry blocks..."

    try {
        $drvLocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\WUBlocker" -Name "DriverUpdatesLocked" -ErrorAction SilentlyContinue).DriverUpdatesLocked -eq 1)

        $unlockRelPaths = @(
            "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
            "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
            "SOFTWARE\Policies\Microsoft\WindowsStore",
            "SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update"
        )
        if (-not $drvLocked) {
            $unlockRelPaths += @(
                "SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching",
                "SOFTWARE\Policies\Microsoft\Windows\DriverSearching",
                "SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
            )
        }
        foreach ($relKey in $unlockRelPaths) {
            if (Test-Path "HKLM:\$relKey") {
                Remove-RegistrySystemDeny -KeyPath $relKey | Out-Null
            }
        }

        $wuPath   = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate"
        $auPath   = "$wuPath\AU"
        $storePath= "HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore"
        $legacyAU = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update"

        if (Test-Path $auPath) {
            Remove-Item -Path $auPath -Recurse -Force 
            Write-Success "Removed AU policy subkey"
        }

        if (Test-Path $wuPath) {
            $vuToRemove = @(
                "DisableWindowsUpdateAccess",
                "SetDisableUXWUAccess", "SetDisablePauseUpdates",
                "WUServer", "WUStatusServer"
            )
            if (-not $drvLocked) {
                $vuToRemove += "ExcludeWUDriversInQualityUpdate"
            }
            foreach ($v in $vuToRemove) {
                Remove-ItemProperty -Path $wuPath -Name $v -Force -ErrorAction SilentlyContinue
            }
            $key = Get-Item $wuPath -ErrorAction SilentlyContinue
            if ($key -and $key.ValueCount -eq 0 -and $key.SubKeyCount -eq 0) {
                Remove-Item -Path $wuPath -Force -ErrorAction SilentlyContinue
            }
            Write-Success "Removed WindowsUpdate policy values"
        }

        if (Test-Path $storePath) {
            if (-not $drvLocked) {
                Remove-ItemProperty -Path $storePath -Name "AutoDownload" -Force -ErrorAction SilentlyContinue
            }
            Remove-ItemProperty -Path $storePath -Name "DisableOSUpgrade" -Force -ErrorAction SilentlyContinue
            Write-Success "Removed WindowsStore policy"
        }

        if (Test-Path $legacyAU) {
            Remove-ItemProperty -Path $legacyAU -Name "AUOptions" -Force -ErrorAction SilentlyContinue
            if (-not $drvLocked) {
                Remove-ItemProperty -Path $legacyAU -Name "IncludeRecommendedUpdates" -Force -ErrorAction SilentlyContinue
            }
            Write-Success "Removed legacy AU values"
        }

        if ($drvLocked) {
            Write-Status "DriverUpdatesLocked=1 detected — preserving DriverSearching & Device Metadata blocks"
            # Перезаписываем блокировку исправленной маской: со старой (SW) SYSTEM не мог прочитать эти политики
            foreach ($relKey in @("SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching",
                                  "SOFTWARE\Policies\Microsoft\Windows\DriverSearching",
                                  "SOFTWARE\Policies\Microsoft\Windows\Device Metadata")) {
                if ((Test-Path "HKLM:\$relKey") -and (Test-RegistrySystemDeny -KeyPath $relKey)) {
                    Add-RegistrySystemDeny -KeyPath $relKey | Out-Null
                }
            }
            # Ключи пункта 3, запертые старой маской (запрет SW = KEY_ENUMERATE_SUB_KEYS для SYSTEM)
            $legacy = $false
            foreach ($relKey in @("SOFTWARE\Microsoft\Windows\CurrentVersion\DeviceInstaller",
                                  "SOFTWARE\Microsoft\PolicyManager\current\device\Update",
                                  "SOFTWARE\Microsoft\WindowsUpdate\UX\Settings",
                                  "SYSTEM\CurrentControlSet\Services\DsmSvc")) {
                try {
                    $sd = (Get-Acl -Path ("Registry::HKEY_LOCAL_MACHINE\" + $relKey) -ErrorAction Stop).Sddl
                    if ($sd -match '\(D;[^;]*;[^;]*SW[^;]*;;;SY\)') { $legacy = $true; break }
                } catch {}
            }
            if ($legacy) {
                Write-Warn "Driver block (menu item 3) keys are locked with an older ACL mask that hides them from SYSTEM."
                Write-Warn "Run menu item 3 -> option 1 once more to re-lock them with the fixed mask (and restore DsmSvc visibility)."
            }
        } else {
            $driverSearchPath = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching"
            if (Test-Path $driverSearchPath) {
                # Штатно SearchOrderConfig=1 присутствует (как и в Enable пункта 3) — возвращаем его, а не удаляем
                New-ItemProperty -Path $driverSearchPath -Name "SearchOrderConfig" -Value 1 -PropertyType DWORD -Force -ErrorAction SilentlyContinue | Out-Null
                Remove-ItemProperty -Path $driverSearchPath -Name "DontSearchWindowsUpdate" -Force -ErrorAction SilentlyContinue
                Write-Success "Restored DriverSearching: SearchOrderConfig=1, DontSearchWindowsUpdate removed (default behavior)"
            }

            $driverPolicyPath = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"
            if (Test-Path $driverPolicyPath) {
                Remove-ItemProperty -Path $driverPolicyPath -Name "DriverUpdateWizardWuSearchEnabled" -Force -ErrorAction SilentlyContinue
                Remove-ItemProperty -Path $driverPolicyPath -Name "DontPromptForWindowsUpdate"        -Force -ErrorAction SilentlyContinue
                Write-Success "Removed DriverSearching policy: WizardWuSearch & DontPrompt (Device Manager WU search restored)"
            }

            $deviceMetaPath = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
            if (Test-Path $deviceMetaPath) {
                Remove-ItemProperty -Path $deviceMetaPath -Name "PreventDeviceMetadataFromNetwork" -Force -ErrorAction SilentlyContinue
                Write-Success "Removed Device Metadata policy: PreventDeviceMetadataFromNetwork (metadata from network restored)"
            }
        }

    } catch {
        Write-ErrorMsg "Failed to remove registry blocks: $_"
        return
    }
    Write-Success "All registry blocks removed."
}

function Disable-UpdateTasks {
    Write-Status "Disabling Windows Update scheduled tasks..."

    $UpdateTasks = @(
        "\Microsoft\Windows\WindowsUpdate\Scheduled Start",
        "\Microsoft\Windows\WindowsUpdate\UpdatesDeployment",
        "\Microsoft\Windows\UpdateOrchestrator\Schedule Scan",
        "\Microsoft\Windows\UpdateOrchestrator\Schedule Scan Static Task",
        "\Microsoft\Windows\UpdateOrchestrator\USO_UxBroker",
        "\Microsoft\Windows\UpdateOrchestrator\UpdateModelTask",
        "\Microsoft\Windows\UpdateOrchestrator\MusUx_UpdateInterval",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot_AC",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot_BAT",
        "\Microsoft\Windows\InstallService\ScanForUpdates",
        "\Microsoft\Windows\InstallService\ScanForUpdatesAsUser",
        "\Microsoft\Windows\WaaSMedic\PerformRemediation",
        "\Microsoft\Windows\WindowsUpdate\sih",
        "\Microsoft\Windows\WindowsUpdate\sihboot"
    )

    $parentTaskCachePaths = @(
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\WaaSMedic",
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\UpdateOrchestrator",
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\InstallService"
    )
    $allUnlockCachePaths = $parentTaskCachePaths
    foreach ($t in $UpdateTasks) {
        $allUnlockCachePaths += ("SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree" + $t)
    }
    foreach ($regPath in ($allUnlockCachePaths | Select-Object -Unique)) {
        if (Test-Path ("Registry::HKEY_LOCAL_MACHINE\" + $regPath)) {
            Remove-RegistrySystemDeny -KeyPath $regPath | Out-Null
        }
    }

    if ($script:InSafeMode) {
        if (Start-ScheduleServiceIfNeeded) { $script:ScheduleSvcStarted = $true }
    }

    foreach ($task in $UpdateTasks) {
        $lastSlash    = $task.LastIndexOf('\')
        $taskFolder   = $task.Substring(0, $lastSlash + 1)
        $taskName     = $task.Substring($lastSlash + 1)
        $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $task.TrimStart('\')

        if (Test-Path $taskFilePath) {
            try {
                Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
                & takeown.exe /F $taskFilePath 2>&1 | Out-Null
                & icacls.exe  $taskFilePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
                & icacls.exe  $taskFilePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe  $taskFilePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
            } catch {}
        }

        $isSelfHealingTask = ($task -like "\Microsoft\Windows\WaaSMedic\*") -or ($task -like "\Microsoft\Windows\UpdateOrchestrator\*") -or ($task -like "*\sih") -or ($task -like "*\sihboot")

        $taskObj = Get-ScheduledTaskSafe -TaskPath $taskFolder -TaskName $taskName
        if (-not $taskObj) {
            if (Test-Path $taskFilePath) {
                if (Ensure-TaskFileSystemDeny -TaskPath $task) {
                    Write-Success "Hardened task (file-ACL deny + XML disabled): $task"
                } else {
                    Write-Warn "Could not apply file-ACL deny: $task"
                }
                if ($isSelfHealingTask) {
                    $leafKey = "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree" + $task
                    if (Test-Path "HKLM:\$leafKey") {
                        $extraSid = if ($leafKey -match "WaaSMedic") { $script:SvcSids["WaaSMedicSvc"] } else { "" }
                        Add-RegistrySystemDeny -KeyPath $leafKey -ExtraServiceSid $extraSid | Out-Null
                    }
                }
            } else {
                Write-Status "Task not found (skipping): $task"
            }
            continue
        }

        $disabled = $false
        try {
            Disable-ScheduledTask -TaskPath $taskFolder -TaskName $taskName `
                -ErrorAction Stop | Out-Null
            Write-Success "Disabled task: $task"
            $disabled = $true
        } catch { }

        if (-not $disabled) {
            try {
                $r = & schtasks.exe /Change /TN $task /Disable 2>&1
                if ($LASTEXITCODE -eq 0) {
                    Write-Success "Disabled task (schtasks): $task"
                    $disabled = $true
                }
            } catch { }
        }

        if (-not $disabled) {
            try {
                $schedSvc = New-Object -ComObject Schedule.Service
                $schedSvc.Connect()
                $schedFolder = $schedSvc.GetFolder($taskFolder.TrimEnd('\'))
                $comTask = $schedFolder.GetTask($taskName)
                $comTask.Enabled = $false
                Write-Success "Disabled task (COM): $task"
                $disabled = $true
            } catch { }
        }

        if (Test-Path $taskFilePath) {
            if (Ensure-TaskFileSystemDeny -TaskPath $task) {
                Write-Success "Hardened task (file-ACL deny): $task"
                $disabled = $true
                if (Test-TaskFileSystemDeny -TaskPath $task) {
                    Write-Status "Verified file deny: $task"
                } else {
                    Write-Warn "Could not verify file deny (continuing): $task"
                }
            } else {
                Write-Warn "Failed to apply file-ACL deny (continuing): $task"
            }
        }

        if ($disabled) {
            try {
                $stObj = Get-ScheduledTaskSafe -TaskPath $taskFolder -TaskName $taskName
                if ($stObj) {
                    $st = $stObj.State
                    if ($st -eq "Disabled") {
                        Write-Status "Verified disabled state: $task"
                    } else {
                        Write-Warn "Task state is '$st' (expected Disabled): $task"
                    }
                }
            } catch { }
        } else {
            Write-Warn "Could not disable task (all methods failed): $task"
        }

        if ($isSelfHealingTask) {
            $leafKey = "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree" + $task
            if (Test-Path "HKLM:\$leafKey") {
                $extraSid = if ($leafKey -match "WaaSMedic") { $script:SvcSids["WaaSMedicSvc"] } else { "" }
                $ok = Add-RegistrySystemDeny -KeyPath $leafKey -ExtraServiceSid $extraSid
                if ($ok) {
                    Write-Success "Hardened TaskCache (registry deny): HKLM:\$leafKey"
                } else {
                    Write-Warn "Failed to harden TaskCache (registry deny): HKLM:\$leafKey"
                }
            }
        }
    }

    foreach ($regPath in @(
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\WaaSMedic",
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\UpdateOrchestrator"
    )) {
        if (-not (Test-Path "HKLM:\$regPath")) { continue }
        $extraSid = if ($regPath -match "WaaSMedic") { $script:SvcSids["WaaSMedicSvc"] } else { "" }
        $ok = Add-RegistrySystemDeny -KeyPath $regPath -ExtraServiceSid $extraSid
        if ($ok) {
            Write-Success "Hardened TaskCache folder (registry deny): HKLM:\$regPath"
            if (Test-RegistrySystemDeny -KeyPath $regPath) {
                Write-Status "Verified registry deny (SYSTEM+TI): HKLM:\$regPath"
            } else {
                Write-Warn "Could not verify full deny (continuing): HKLM:\$regPath"
            }
        } else {
            Write-Warn "Failed to harden TaskCache folder (registry deny): HKLM:\$regPath"
        }
    }

    Stop-ScheduleServiceIfStarted
    Write-Success "Task disable pass complete."
}

function Enable-UpdateTasks {
    Write-Status "Enabling Windows Update scheduled tasks..."

    $drvLocked = ((Get-ItemProperty -Path "HKLM:\SOFTWARE\WUBlocker" -Name "DriverUpdatesLocked" -ErrorAction SilentlyContinue).DriverUpdatesLocked -eq 1)

    $UpdateTasks = @(
        "\Microsoft\Windows\WindowsUpdate\Scheduled Start",
        "\Microsoft\Windows\WindowsUpdate\UpdatesDeployment",
        "\Microsoft\Windows\UpdateOrchestrator\Schedule Scan",
        "\Microsoft\Windows\UpdateOrchestrator\Schedule Scan Static Task",
        "\Microsoft\Windows\UpdateOrchestrator\USO_UxBroker",
        "\Microsoft\Windows\UpdateOrchestrator\UpdateModelTask",
        "\Microsoft\Windows\UpdateOrchestrator\MusUx_UpdateInterval",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot_AC",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot_BAT",
        "\Microsoft\Windows\WaaSMedic\PerformRemediation",
        "\Microsoft\Windows\WindowsUpdate\sih",
        "\Microsoft\Windows\WindowsUpdate\sihboot"
    )
    if ($drvLocked) {
        Write-Status "DriverUpdatesLocked=1 detected — keeping InstallService\ScanForUpdates* tasks disabled"
    } else {
        $UpdateTasks += @(
            "\Microsoft\Windows\InstallService\ScanForUpdates",
            "\Microsoft\Windows\InstallService\ScanForUpdatesAsUser"
        )
    }

    Write-Status "Removing task file-ACL deny entries (pre-pass)..."
    foreach ($task in $UpdateTasks) {
        $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $task.TrimStart('\')
        if (Test-Path $taskFilePath) {
            Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
            & takeown.exe /F $taskFilePath 2>&1 | Out-Null
            & icacls.exe $taskFilePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
            & icacls.exe $taskFilePath /remove:d "*S-1-5-18"                      2>&1 | Out-Null
            & icacls.exe $taskFilePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null

            if (Set-TaskXmlEnabled -TaskFilePath $taskFilePath -Enabled $true) {
                Write-Success "Patched task XML back to enabled: $task"
            }

            & icacls.exe $taskFilePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
        }
    }

    Write-Status "Removing TaskCache registry deny entries (pre-pass)..."
    $taskCachePaths = @(
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\WaaSMedic",
        "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\Microsoft\Windows\UpdateOrchestrator"
    )
    foreach ($task in $UpdateTasks) {
        $leafKey = "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree" + $task
        $taskCachePaths += $leafKey
    }
    foreach ($regPath in ($taskCachePaths | Select-Object -Unique)) {
        if (-not (Test-Path ("Registry::HKEY_LOCAL_MACHINE\" + $regPath))) {
            Write-Status "TaskCache key not present (skipping): HKLM:\$regPath"
            continue
        }
        $ok = Remove-RegistrySystemDeny -KeyPath $regPath
        if ($ok) {
            Write-Success "Restored TaskCache ACL: HKLM:\$regPath"
            if (-not (Test-RegistrySystemDeny -KeyPath $regPath)) {
                Write-Status "Verified registry restore: HKLM:\$regPath"
            } else {
                Write-Warn "Registry still appears denied to SYSTEM: HKLM:\$regPath"
            }
        } else {
            Write-Warn "Failed to restore TaskCache ACL (continuing): HKLM:\$regPath"
        }
    }

    if ($script:InSafeMode) {
        if (Start-ScheduleServiceIfNeeded) { $script:ScheduleSvcStarted = $true }
    }

    foreach ($task in $UpdateTasks) {
        $lastSlash  = $task.LastIndexOf('\')
        $taskFolder = $task.Substring(0, $lastSlash + 1)
        $taskName   = $task.Substring($lastSlash + 1)

        $taskObj = Get-ScheduledTaskSafe -TaskPath $taskFolder -TaskName $taskName
        if (-not $taskObj) {
            $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $task.TrimStart('\')
            if (Test-Path $taskFilePath) {
                Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
                & takeown.exe /F $taskFilePath 2>&1 | Out-Null
                & icacls.exe $taskFilePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null
                & icacls.exe $taskFilePath /remove:d "*S-1-5-18" 2>&1 | Out-Null
                & icacls.exe $taskFilePath /remove:d "NT SERVICE\TrustedInstaller" 2>&1 | Out-Null
                Set-TaskXmlEnabled -TaskFilePath $taskFilePath -Enabled $true | Out-Null
                # Планировщик не видит задачу — регистрируем её заново из исправленного XML.
                # Значения «Enabled» в TaskCache\Tree не существует, запись туда ничего не включает.
                $reg = $false
                if (Test-ScheduleServiceAvailable) {
                    $null = & schtasks.exe /Create /XML $taskFilePath /TN $task /F 2>&1
                    $reg = ($LASTEXITCODE -eq 0)
                }
                if ($reg) {
                    Write-Success "Re-registered task from XML: $task"
                } else {
                    Write-Warn "Task file restored, but the Task Scheduler could not re-register it now (re-run Enable after reboot): $task"
                }
            } else {
                Write-Status "Task not found (skipping): $task"
            }
            continue
        }

        $enabled = $false

        try {
            Enable-ScheduledTask -TaskPath $taskFolder -TaskName $taskName `
                -ErrorAction Stop | Out-Null
            Write-Success "Enabled task: $task"
            $enabled = $true
        } catch { }

        if ($enabled) { continue }

        try {
            $r = & schtasks.exe /Change /TN $task /Enable 2>&1
            if ($LASTEXITCODE -eq 0) {
                Write-Success "Enabled task (schtasks): $task"
                $enabled = $true
            }
        } catch { }

        if ($enabled) { continue }

        try {
            $schedSvc = New-Object -ComObject Schedule.Service
            $schedSvc.Connect()
            $schedFolder = $schedSvc.GetFolder($taskFolder.TrimEnd('\'))
            $existingTask = $schedFolder.GetTask($taskName)
            $taskDef = $existingTask.Definition
            $taskDef.Settings.Enabled = $true
            $schedFolder.RegisterTaskDefinition($taskName, $taskDef, 6, $null, $null, 0) | Out-Null
            $newState = ($schedFolder.GetTask($taskName)).State
            if ($newState -ne 1) {   
                Write-Success "Enabled task (COM re-register): $task"
                $enabled = $true
            }
        } catch { }

        if ($enabled) { continue }

        $isWaaSMedic = ($task -like "\Microsoft\Windows\WaaSMedic\*")
        if (-not $enabled -and $isWaaSMedic) {
            try {
                Write-Warn "Attempting WaaSMedicSvc suspend + XML re-import for: $task"
                $waasRunning = (Get-Service WaaSMedicSvc -ErrorAction SilentlyContinue).Status -eq 'Running'

                if ($waasRunning) {
                    & sc.exe stop WaaSMedicSvc 2>&1 | Out-Null
                    $deadline = (Get-Date).AddSeconds(6)
                    while ((Get-Service WaaSMedicSvc -ErrorAction SilentlyContinue).Status -eq 'Running' `
                           -and (Get-Date) -lt $deadline) {
                        Start-Sleep -Milliseconds 300
                    }
                }

                $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $task.TrimStart('\')
                if (Test-Path $taskFilePath) {
                    Enable-TokenPrivilege "SeTakeOwnershipPrivilege"
                    & takeown.exe /F $taskFilePath 2>&1 | Out-Null
                    & icacls.exe $taskFilePath /grant "*S-1-5-32-544:(F)" 2>&1 | Out-Null

                    $xml = Get-Content $taskFilePath -Raw -ErrorAction Stop
                    $schedSvc2 = New-Object -ComObject Schedule.Service
                    $schedSvc2.Connect()
                    $schedFolder2 = $schedSvc2.GetFolder($taskFolder.TrimEnd('\'))
                    try {
                        $schedFolder2.RegisterTask($taskName, $xml, 6, $null, $null, 0) | Out-Null
                        Write-Success "Enabled task (WaaSMedic XML re-import): $task"
                        $enabled = $true
                    } catch {
                        Write-Warn "WaaSMedic COM re-import failed: $_ — trying schtasks /Create /XML fallback"
                        $r4b = & schtasks.exe /Create /XML $taskFilePath /TN $task /F 2>&1
                        if ($LASTEXITCODE -eq 0) {
                            Write-Success "Enabled task (schtasks /Create /XML): $task"
                            $enabled = $true
                        } else {
                            Write-Warn "schtasks /Create /XML also failed ($LASTEXITCODE): $r4b"
                        }
                    }
                }

                if ($waasRunning) {
                    & sc.exe start WaaSMedicSvc 2>&1 | Out-Null
                }
            } catch {
                Write-Warn "WaaSMedic re-import failed: $_"
                try { & sc.exe start WaaSMedicSvc 2>&1 | Out-Null } catch { }
            }
        }

        if ($enabled) { continue }

        if (-not $enabled) {
            # Последняя попытка — перерегистрация из XML (значения «Enabled» в TaskCache\Tree нет)
            $taskFilePath = Join-Path "$env:SystemRoot\System32\Tasks" $task.TrimStart('\')
            if (Test-Path $taskFilePath) {
                $null = & schtasks.exe /Create /XML $taskFilePath /TN $task /F 2>&1
                if ($LASTEXITCODE -eq 0) {
                    Write-Success "Re-registered task from XML: $task"
                    $enabled = $true
                }
            }
        }

        if (-not $enabled) {
            Write-Warn "Could not enable task (all methods failed): $task"
        }
    }
    Stop-ScheduleServiceIfStarted
    Write-Success "Task enable pass complete."
}

# ==============================================================================
# Ручной режим (-Action ManualMode / AutoMode): Windows ничего не скачивает и не ставит в фоне
# (обновления, драйверы через WU и поиск драйверов PnP, метаданные устройств, приложения Store,
# P2P Delivery Optimization), но «Проверить наличие обновлений» в Параметрах работает.
# Только поддерживаемые политики, без блокировок служб/задач/ACL — откат = удаление значений.
# Флаг HKLM\SOFTWARE\WUBlocker\ManualUpdateMode=1 читают и Enable этого скрипта, и DriverUpdates.ps1.
# ==============================================================================

$script:WUBlockerKey = "HKLM:\SOFTWARE\WUBlocker"
$script:WUPolicyPath = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate"

# Shared = значение пишет и DriverUpdates.ps1 (пункт 3); при DriverUpdatesLocked=1 оно не удаляется.
$script:ManualModeValues = @(
    @{ Path = "$($script:WUPolicyPath)\AU";                                      Name = "NoAutoUpdate";                     Value = 1; Shared = $false; Desc = "No automatic scan/download/install/restart" },
    @{ Path = $script:WUPolicyPath;                                              Name = "SetAllowOptionalContent";          Value = 0; Shared = $false; Desc = "No automatic optional updates / feature rollouts" },
    @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization"; Name = "DODownloadMode";                   Value = 0; Shared = $false; Desc = "Delivery Optimization: HTTP only, no peer-to-peer" },
    @{ Path = $script:WUPolicyPath;                                              Name = "ExcludeWUDriversInQualityUpdate";  Value = 1; Shared = $true;  Desc = "Drivers are not delivered by Windows Update" },
    @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching";       Name = "SearchOrderConfig";                Value = 0; Shared = $true;  Desc = "New devices: Windows Update is not searched for drivers" },
    @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching";       Name = "DontSearchWindowsUpdate";          Value = 1; Shared = $true;  Desc = "Windows Update driver search turned off (legacy policy)" },
    @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata";       Name = "PreventDeviceMetadataFromNetwork"; Value = 1; Shared = $true;  Desc = "Device metadata/companion apps are not downloaded" },
    @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore";                  Name = "AutoDownload";                     Value = 2; Shared = $true;  Desc = "Microsoft Store apps are not updated in the background" }
)

# Значения, которые ломают ручную проверку или принудительно ставят обновления в обход NoAutoUpdate
$script:ManualModeConflicts = @(
    "SetDisableUXWUAccess", "DisableWindowsUpdateAccess", "DoNotConnectToWindowsUpdateInternetLocations",
    "SetDisablePauseUpdates",
    "SetComplianceDeadline", "SetComplianceDeadlineForQU", "SetComplianceDeadlineForFU",
    "ConfigureDeadlineForQualityUpdates", "ConfigureDeadlineForFeatureUpdates",
    "ConfigureDeadlineGracePeriod", "ConfigureDeadlineGracePeriodForFeatureUpdates", "ConfigureDeadlineNoAutoReboot",
    "ConfigureDeadlineNoAutoRebootForFeatureUpdates", "ConfigureDeadlineNoAutoRebootForQualityUpdates"
)

function Test-ManualModeFlag {
    return ((Get-ItemProperty -Path $script:WUBlockerKey -Name "ManualUpdateMode" -ErrorAction SilentlyContinue).ManualUpdateMode -eq 1)
}

function Test-DriverUpdatesLocked {
    return ((Get-ItemProperty -Path $script:WUBlockerKey -Name "DriverUpdatesLocked" -ErrorAction SilentlyContinue).DriverUpdatesLocked -eq 1)
}

# Признаки полной блокировки этого скрипта (-Action Disable): редирект WU на localhost
# или переименованная библиотека WaaSMedic. Отключённая служба без этих признаков — не наша блокировка.
function Test-FullBlockActive {
    $wuServer = (Get-ItemProperty -Path $script:WUPolicyPath -Name "WUServer" -ErrorAction SilentlyContinue).WUServer
    if ($wuServer -eq "http://localhost") { return $true }
    if (Test-Path ("$env:SystemRoot\System32\WaaSMedicSvc.dll" + $script:WaaSMedicBackupSuffix)) { return $true }
    return $false
}

function Set-PolicyDwordSafe {
    param([string]$Path, [string]$Name, [int]$Value)
    $cur = (Get-ItemProperty -Path $Path -Name $Name -ErrorAction SilentlyContinue).$Name
    if ($null -ne $cur -and "$cur" -eq "$Value") { return $true }
    for ($i = 0; $i -lt 2; $i++) {
        try {
            if (-not (Test-Path $Path)) { New-Item -Path $Path -Force -ErrorAction Stop | Out-Null }
            New-ItemProperty -Path $Path -Name $Name -Value $Value -PropertyType DWord -Force -ErrorAction Stop | Out-Null
            return $true
        } catch {
            if ($i -gt 0) { break }
            # Остаток старой блокировки на разделе (или родителе) — снимаем запрет и пробуем ещё раз
            $rel = $Path -replace '^HKLM:\\', ''
            if (-not (Test-Path $Path)) { $rel = Split-Path $rel -Parent }
            Remove-RegistrySystemDeny -KeyPath $rel | Out-Null
        }
    }
    return $false
}

function Remove-PolicyValueSafe {
    param([string]$Path, [string]$Name)
    if (-not (Test-Path $Path)) { return $true }
    if ($null -eq (Get-ItemProperty -Path $Path -Name $Name -ErrorAction SilentlyContinue)) { return $true }
    try { Remove-ItemProperty -Path $Path -Name $Name -Force -ErrorAction Stop; return $true } catch {}
    Remove-RegistrySystemDeny -KeyPath ($Path -replace '^HKLM:\\', '') | Out-Null
    try { Remove-ItemProperty -Path $Path -Name $Name -Force -ErrorAction Stop; return $true } catch { return $false }
}

function Remove-KeyIfEmpty {
    param([string]$Path)
    $k = Get-Item -Path $Path -ErrorAction SilentlyContinue
    if ($k -and $k.ValueCount -eq 0 -and $k.SubKeyCount -eq 0) {
        Remove-Item -Path $Path -Force -ErrorAction SilentlyContinue
    }
}

function Set-ManualModePolicies {
    Write-Status "Applying manual update mode policies..."

    # Остатки полной блокировки и снимок значений, мешающих ручному режиму
    foreach ($relKey in @("SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "SOFTWARE\Policies\Microsoft\WindowsStore")) {
        if ((Test-Path "HKLM:\$relKey") -and (Test-RegistrySystemDeny -KeyPath $relKey)) {
            Remove-RegistrySystemDeny -KeyPath $relKey | Out-Null
        }
    }

    $auPath = "$($script:WUPolicyPath)\AU"
    # Состояние должно совпадать с групповой политикой «Отключено»: без AUOptions и расписания
    foreach ($n in @("AUOptions", "ScheduledInstallDay", "ScheduledInstallTime", "ScheduledInstallEveryWeek",
                     "ScheduledInstallFirstWeek", "ScheduledInstallSecondWeek", "ScheduledInstallThirdWeek", "ScheduledInstallFourthWeek")) {
        if ($null -ne (Get-ItemProperty -Path $auPath -Name $n -ErrorAction SilentlyContinue)) {
            if (Remove-PolicyValueSafe -Path $auPath -Name $n) { Write-Status "  Removed conflicting AU value: $n" }
        }
    }
    foreach ($n in $script:ManualModeConflicts) {
        if ($null -ne (Get-ItemProperty -Path $script:WUPolicyPath -Name $n -ErrorAction SilentlyContinue)) {
            if (Remove-PolicyValueSafe -Path $script:WUPolicyPath -Name $n) {
                Write-Warn "  Removed policy that blocks manual updates or forces installs: $n"
            }
        }
    }
    $wuServer = (Get-ItemProperty -Path $script:WUPolicyPath -Name "WUServer" -ErrorAction SilentlyContinue).WUServer
    if ($wuServer) {
        Write-Warn "  WUServer policy points to '$wuServer' — manual checks go to that server, not Microsoft."
    }

    $ok = $true
    foreach ($v in $script:ManualModeValues) {
        if (Set-PolicyDwordSafe -Path $v.Path -Name $v.Name -Value $v.Value) {
            Write-Success "  $($v.Name)=$($v.Value) — $($v.Desc)"
        } else {
            $ok = $false
            Write-Warn "  Could not set $($v.Name) in $($v.Path)"
        }
    }
    return $ok
}

function Remove-ManualModePolicies {
    $drvLocked = Test-DriverUpdatesLocked
    if ($drvLocked) {
        Write-Status "DriverUpdatesLocked=1 (menu item 3) — driver, device metadata and Store values are kept"
    }
    foreach ($v in $script:ManualModeValues) {
        if ($v.Shared -and $drvLocked) { continue }
        if (Remove-PolicyValueSafe -Path $v.Path -Name $v.Name) {
            Write-Success "  Removed $($v.Name) (Windows default restored)"
        } else {
            Write-Warn "  Could not remove $($v.Name) from $($v.Path)"
        }
    }
    foreach ($p in @("$($script:WUPolicyPath)\AU", $script:WUPolicyPath,
                     "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization",
                     "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching",
                     "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata",
                     "HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore")) {
        Remove-KeyIfEmpty -Path $p
    }
}

function Enable-ManualUpdateMode {
    if (-not (Test-Path $script:WUBlockerKey)) { New-Item -Path $script:WUBlockerKey -Force | Out-Null }
    New-ItemProperty -Path $script:WUBlockerKey -Name "ManualUpdateMode" -Value 1 -PropertyType DWord -Force | Out-Null

    if (Test-FullBlockActive) {
        Write-Warn "The full Windows Update block is active: nothing is downloaded now, but manual installs are impossible too."
        Write-Warn "Manual mode is remembered and will be applied automatically when the full block is lifted (-Action Enable)."
        return
    }

    $ok = Set-ManualModePolicies

    $wuStart = (Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\wuauserv" -Name "Start" -ErrorAction SilentlyContinue).Start
    if ($wuStart -eq 4) {
        Write-Warn "wuauserv is disabled (Start=4) — manual 'Check for updates' will fail until the service is enabled again."
    }

    # Службы обновления запускаются по требованию и при следующем старте прочитают новые политики.
    # BITS не трогаем — им пользуются и другие программы. Во время установки (TrustedInstaller
    # работает) службы не останавливаем, чтобы не прервать её; ожидание остановки ограничено.
    if ((Get-Service -Name "TrustedInstaller" -ErrorAction SilentlyContinue).Status -eq 'Running') {
        Write-Warn "An update/servicing operation is in progress — services are left running; the policies apply when it finishes."
    } else {
        Write-Status "Stopping running update services so the new policies apply right away..."
        foreach ($svc in @("UsoSvc", "wuauserv", "DoSvc")) {
            $s = Get-Service -Name $svc -ErrorAction SilentlyContinue
            if (-not $s -or $s.Status -ne 'Running') { continue }
            & sc.exe stop $svc 2>&1 | Out-Null
            $deadline = (Get-Date).AddSeconds(15)
            do {
                Start-Sleep -Milliseconds 300
                $st = (Get-Service -Name $svc -ErrorAction SilentlyContinue).Status
            } while ($st -ne 'Stopped' -and (Get-Date) -lt $deadline)
            if ($st -eq 'Stopped') { Write-Success "  Stopped (starts on demand): $svc" }
            else { Write-Warn "  $svc did not stop within 15 s — the policies apply on its next start" }
        }
    }

    Write-Host ""
    if ($ok) {
        Write-Host "MANUAL UPDATE MODE IS ON: nothing is downloaded or installed in the background." -ForegroundColor Green
    } else {
        Write-Host "MANUAL UPDATE MODE IS PARTIALLY APPLIED — see warnings above." -ForegroundColor Yellow
    }
    Write-Host "To install security updates: Settings > Windows Update > 'Check for updates', then 'Download & install'." -ForegroundColor Yellow
    Write-Host "Not covered: drivers inside cumulative updates, Defender definitions (own channel), apps from device INF packages." -ForegroundColor DarkGray
    Write-Host "If an update hangs at 'Pending download': Pause updates, then Resume, or install the .msu from catalog.update.microsoft.com." -ForegroundColor DarkGray
}

function Disable-ManualUpdateMode {
    Remove-ItemProperty -Path $script:WUBlockerKey -Name "ManualUpdateMode" -Force -ErrorAction SilentlyContinue

    if (Test-FullBlockActive) {
        # Значения, которые ставит только ручной режим (полная блокировка их не пишет и после Enable
        # не удаляет), убираем сразу; ключи полной блокировки после правки запираем обратно
        $drvLocked = Test-DriverUpdatesLocked
        $own = @(
            @{ Path = $script:WUPolicyPath;                                              Name = "SetAllowOptionalContent" },
            @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization"; Name = "DODownloadMode" }
        )
        if (-not $drvLocked) {
            $own += @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"; Name = "SearchOrderConfig" }
            $own += @{ Path = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"; Name = "DontSearchWindowsUpdate" }
        }
        foreach ($v in $own) {
            if ($null -eq (Get-ItemProperty -Path $v.Path -Name $v.Name -ErrorAction SilentlyContinue)) { continue }
            $rel = $v.Path -replace '^HKLM:\\', ''
            $wasLocked = Test-RegistrySystemDeny -KeyPath $rel
            if (Remove-PolicyValueSafe -Path $v.Path -Name $v.Name) { Write-Success "  Removed manual-mode value: $($v.Name)" }
            if ($wasLocked) { Add-RegistrySystemDeny -KeyPath $rel | Out-Null }
        }
        Write-Warn "Manual mode turned off, but the full Windows Update block is still active."
        Write-Warn "Lift it with -Action Enable (menu item 5) to get automatic updates back."
        return
    }

    Write-Status "Restoring automatic (background) Windows updates..."
    Remove-ManualModePolicies
    Write-Host ""
    Write-Host "AUTOMATIC UPDATES RESTORED: Windows downloads and installs updates in the background again." -ForegroundColor Green
}

function Show-ManualModeStatus {
    Write-Status "── Manual update mode (background downloads) ─────────────────────"
    $flag = Test-ManualModeFlag
    $setCount = 0
    foreach ($v in $script:ManualModeValues) {
        $cur = (Get-ItemProperty -Path $v.Path -Name $v.Name -ErrorAction SilentlyContinue).($v.Name)
        $isSet = ($null -ne $cur -and "$cur" -eq "$($v.Value)")
        if ($isSet) { $setCount++ }
        $shown = if ($null -ne $cur) { $cur } else { "(not set)" }
        Write-Host ("  {0,-40}" -f $v.Name) -NoNewline
        Write-Host " = $shown" -ForegroundColor $(if ($isSet) { 'Green' } else { 'DarkGray' }) -NoNewline
        Write-Host "  $($v.Desc)" -ForegroundColor DarkGray
    }
    $conflicts = @()
    foreach ($n in $script:ManualModeConflicts) {
        if ($null -ne (Get-ItemProperty -Path $script:WUPolicyPath -Name $n -ErrorAction SilentlyContinue)) { $conflicts += $n }
    }
    if ($conflicts.Count -gt 0) {
        Write-Host "  Conflicting policies present: $($conflicts -join ', ')" -ForegroundColor Yellow
    }

    $total = $script:ManualModeValues.Count
    if ($flag -and $setCount -eq $total) {
        Write-Host "  Manual mode: ON — no background downloads/installs ($setCount/$total)" -ForegroundColor Green
    } elseif ($flag) {
        Write-Host "  Manual mode: ON (flag set), policies applied $setCount/$total" -ForegroundColor Yellow
    } elseif ($setCount -gt 0) {
        Write-Host "  Manual mode: OFF (flag not set), $setCount/$total related values present (other modules or full block)" -ForegroundColor Yellow
    } else {
        Write-Host "  Manual mode: OFF — Windows default background updates" -ForegroundColor Cyan
    }
    Write-Host ""
}

function Show-CurrentStatus {
    Write-Host "`nCurrent Windows Update Status:" -ForegroundColor Yellow
    Write-Host "--------------------------------" -ForegroundColor Yellow

    $script:cntBlock  = 0
    $script:cntEnable = 0
    $script:cntTotal  = 0

    function Record-Check {
        param([bool]$IsBlocked)   
        $script:cntTotal++
        if ($IsBlocked) { $script:cntBlock++ } else { $script:cntEnable++ }
    }

    function State-Color { param([bool]$IsBlocked)
        if ($IsBlocked) { return 'Red' } else { return 'Green' }
    }

    Write-Status "── Services ────────────────────────────────────────────────────────"

    $AllServices = $UpdateServices + $OptionalServices
    foreach ($svc in $AllServices) {
        $relPath = "SYSTEM\CurrentControlSet\Services\$svc"
        $psPath  = "HKLM:\$relPath"

        $svcObj = Get-Service -Name $svc -ErrorAction SilentlyContinue
        if (-not $svcObj -and -not (Test-Path $psPath)) {
            Write-Host "  $svc" -ForegroundColor Gray -NoNewline
            Write-Host " : not installed (skipped)" -ForegroundColor DarkGray
            continue
        }

        $startVal = $null
        try { $startVal = (Get-ItemProperty $psPath -Name "Start" -ErrorAction Stop).Start } catch { }

        $startDesc = switch ($startVal) {
            4 { "Disabled(4)" }    
            3 { "Manual(3)" }
            2 { "Auto(2)" }
            1 { "Boot(1)" }
            0 { "System(0)" }
            default { "Unknown($startVal)" }
        }
        $startBlocked = ($startVal -eq 4)

        $hasDeny = Test-RegistrySystemDeny -KeyPath $relPath
        $denyDesc = if ($hasDeny) { "SYS-DENY=YES" } else { "SYS-DENY=NO" }

        $daclLocked = Test-ServiceDaclLocked -ServiceName $svc
        $daclDesc   = if ($daclLocked) { "SC-DENY=YES" } else { "SC-DENY=NO" }

        if ($svcObj) {
            $running = ($svcObj.Status -eq 'Running')
            $runDesc = $svcObj.Status
        } else {
            # Раздел есть, а SCM службу не загрузил — так бывает после блокировки старой версией скрипта
            $running = $false
            $runDesc = "NOT-LOADED-BY-SCM"
        }

        $triggerPath = "HKLM:\SYSTEM\CurrentControlSet\Services\$svc\TriggerInfo"
        $hasTriggers = Test-Path $triggerPath
        # Триггеры считаются удалёнными, только если их удалил этот скрипт (есть резервная копия):
        # у части служб триггеров нет и в штатной Windows
        $trigBak = $null
        try { $trigBak = (Get-ItemProperty -Path $script:TriggerBackupKey -Name $svc -ErrorAction Stop).$svc } catch {}
        $triggersRemoved = (-not $hasTriggers) -and [bool]$trigBak
        $triggerDesc = if ($hasTriggers) { "TRIGGERS=YES" } elseif ($triggersRemoved) { "TRIGGERS=REMOVED" } else { "TRIGGERS=NONE" }

        $hasRecovery = $false
        try {
            $fa = (Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$svc" -Name "FailureActions" -ErrorAction Stop).FailureActions
            if ($fa -and $fa.Length -gt 16) {
                $cActions = [BitConverter]::ToInt32($fa, 12)
                $hasRecovery = ($cActions -gt 0)
                if ($hasRecovery) {
                    $allNone = $true
                    for ($i = 0; $i -lt $cActions -and (16 + $i * 8 + 4) -le $fa.Length; $i++) {
                        $actionType = [BitConverter]::ToInt32($fa, 16 + $i * 8)
                        if ($actionType -ne 0) { $allNone = $false; break }
                    }
                    if ($allNone) { $hasRecovery = $false }
                }
            }
        } catch {}
        $recoveryDesc = if ($hasRecovery) { "RECOVERY=YES" } else { "RECOVERY=NO" }

        $startCol    = if ($startBlocked)   { 'Red' } else { 'Green' }
        $denyCol     = if ($hasDeny)        { 'Red' } else { 'Green' }
        $daclCol     = if ($daclLocked)     { 'Red' } else { 'Green' }
        $triggerCol  = if ($triggersRemoved) { 'Red' } elseif ($hasTriggers) { 'Green' } else { 'DarkGray' }
        $runCol      = if (-not $svcObj) { 'Red' } elseif ($running) { 'Yellow' } else { 'Cyan' }

        Write-Host ("  {0,-16}" -f $svc) -NoNewline
        Write-Host " Start=$startDesc" -ForegroundColor $startCol -NoNewline
        Write-Host "  $denyDesc"        -ForegroundColor $denyCol -NoNewline
        Write-Host "  $daclDesc"        -ForegroundColor $daclCol -NoNewline
        Write-Host "  $triggerDesc"     -ForegroundColor $triggerCol -NoNewline
        Write-Host "  Status=$runDesc"  -ForegroundColor $runCol

        Record-Check -IsBlocked $startBlocked
        Record-Check -IsBlocked $hasDeny
        Record-Check -IsBlocked $daclLocked
        Record-Check -IsBlocked $triggersRemoved
    }

    Write-Status "── Registry policies ───────────────────────────────────────────────"

    $wuPath    = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate"
    $auPath    = "$wuPath\AU"
    $storePath = "HKLM:\SOFTWARE\Policies\Microsoft\WindowsStore"
    $legacyAU  = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update"

    $regChecks = @(
        @{ Path=$auPath;    Name="NoAutoUpdate";             Expect=1;                     Desc="Auto-updates blocked";                      NotSetDesc="Auto-updates download & install automatically" },
        @{ Path=$auPath;    Name="AUOptions";                Expect=1;                     Desc="AU set to notify-only";                     NotSetDesc="AU uses default behavior (auto-download & install)" },
        @{ Path=$auPath;    Name="UseWUServer";              Expect=1;                     Desc="Redirected to WSUS (localhost)";            NotSetDesc="Uses Microsoft Windows Update servers directly" },
        @{ Path=$wuPath;    Name="DisableWindowsUpdateAccess";      Expect=1;             Desc="WU access blocked";                         NotSetDesc="WU settings accessible to all users" },
        @{ Path=$wuPath;    Name="ExcludeWUDriversInQualityUpdate"; Expect=1;             Desc="Driver updates excluded from quality rolls"; NotSetDesc="Driver updates included in quality update rolls" },
        @{ Path=$wuPath;    Name="SetDisableUXWUAccess";            Expect=1;             Desc="WU UI disabled";                            NotSetDesc="WU UI fully accessible to users" },
        @{ Path=$wuPath;    Name="SetDisablePauseUpdates";          Expect=1;             Desc="Pause-updates button locked";               NotSetDesc="Users can freely pause updates" },
        @{ Path=$wuPath;    Name="WUServer";                        Expect="http://localhost"; Desc="WSUS redirected → localhost";           NotSetDesc="Uses Microsoft WU servers (no WSUS redirect)" },
        @{ Path=$wuPath;    Name="WUStatusServer";                  Expect="http://localhost"; Desc="Status server → localhost";            NotSetDesc="Reports update status to Microsoft servers" },
        @{ Path=$storePath; Name="AutoDownload";             Expect=2;                     Desc="Store auto-download disabled";              NotSetDesc="Store apps auto-download & install enabled" },
        @{ Path=$storePath; Name="DisableOSUpgrade";         Expect=1;                     Desc="OS upgrades blocked";                       NotSetDesc="OS upgrades allowed via Windows Update" },
        @{ Path=$legacyAU;  Name="AUOptions";                Expect=1;                     Desc="Legacy AU set to notify-only";              NotSetDesc="Legacy AU uses default behavior" },
        @{ Path=$legacyAU;  Name="IncludeRecommendedUpdates";Expect=0;                     Desc="Recommended updates excluded";              NotSetDesc="Recommended updates included by default" }
    )

    $driverSearchPath  = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching"
    $driverPolicyPath  = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\DriverSearching"
    $deviceMetaPath    = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\Device Metadata"
    $driverSearchChecks = @(
        @{ Path=$driverSearchPath; Name="SearchOrderConfig";                 Expect=0; Desc="Driver search order blocked";            NotSetDesc="Windows searches WU automatically for drivers" },
        @{ Path=$driverSearchPath; Name="DontSearchWindowsUpdate";           Expect=1; Desc="WU not searched for drivers";            NotSetDesc="WU searched for drivers when not found locally" },
        @{ Path=$driverPolicyPath; Name="DriverUpdateWizardWuSearchEnabled"; Expect=0; Desc="Device Manager WU search disabled";      NotSetDesc="Device Manager searches WU for drivers on demand" },
        @{ Path=$driverPolicyPath; Name="DontPromptForWindowsUpdate";        Expect=1; Desc="WU driver prompt suppressed";            NotSetDesc="User prompted to search WU when driver not found" },
        @{ Path=$deviceMetaPath;   Name="PreventDeviceMetadataFromNetwork";  Expect=1; Desc="Device metadata blocked from network";   NotSetDesc="Device metadata (icons/apps) downloaded from network" }
    )

    foreach ($chk in $regChecks) {
        if (-not (Test-Path $chk.Path)) {
            Write-Host ("  {0,-40}" -f $chk.Name) -NoNewline
            Write-Host " = (not set)" -ForegroundColor Green -NoNewline
            Write-Host "  ← $($chk.NotSetDesc)" -ForegroundColor DarkGray
            Record-Check -IsBlocked $false
            continue
        }
        $val = (Get-ItemProperty -Path $chk.Path -Name $chk.Name -ErrorAction SilentlyContinue).$($chk.Name)
        $isSet = ($null -ne $val -and "$val" -eq "$($chk.Expect)")
        $current = if ($null -ne $val) { $val } else { "(not set)" }
        $col = if ($isSet) { 'Red' } else { 'Green' }

        Write-Host ("  {0,-40}" -f $chk.Name) -NoNewline
        Write-Host (" = $current") -ForegroundColor $col -NoNewline
        if ($isSet) {
            Write-Host "  ✓ $($chk.Desc)" -ForegroundColor DarkGray
        } else {
            Write-Host "  ← $($chk.NotSetDesc)" -ForegroundColor DarkGray
        }
        Record-Check -IsBlocked $isSet
    }

    Write-Status "── Driver search policy (DriverSearching) ──────────────────────────"

    foreach ($chk in $driverSearchChecks) {
        if (-not (Test-Path $chk.Path)) {
            Write-Host ("  {0,-40}" -f $chk.Name) -NoNewline
            Write-Host " = (not set)" -ForegroundColor Green -NoNewline
            Write-Host "  ← $($chk.NotSetDesc)" -ForegroundColor DarkGray
            Record-Check -IsBlocked $false
            continue
        }
        $val = (Get-ItemProperty -Path $chk.Path -Name $chk.Name -ErrorAction SilentlyContinue).$($chk.Name)
        $isSet = ($null -ne $val -and "$val" -eq "$($chk.Expect)")
        $current = if ($null -ne $val) { $val } else { "(not set)" }
        $col = if ($isSet) { 'Red' } else { 'Green' }

        Write-Host ("  {0,-40}" -f $chk.Name) -NoNewline
        Write-Host (" = $current") -ForegroundColor $col -NoNewline
        if ($isSet) {
            Write-Host "  ✓ $($chk.Desc)" -ForegroundColor DarkGray
        } else {
            Write-Host "  ← $($chk.NotSetDesc)" -ForegroundColor DarkGray
        }
        Record-Check -IsBlocked $isSet
    }

    Write-Status "── Scheduled tasks ─────────────────────────────────────────────────"

    if ($script:InSafeMode -and -not (Test-ScheduleServiceAvailable)) {
        if (Start-ScheduleServiceIfNeeded) { $script:ScheduleSvcStarted = $true }
    }

    $StatusTasks = @(
        "\Microsoft\Windows\WindowsUpdate\Scheduled Start",
        "\Microsoft\Windows\WindowsUpdate\UpdatesDeployment",
        "\Microsoft\Windows\UpdateOrchestrator\Schedule Scan",
        "\Microsoft\Windows\UpdateOrchestrator\Schedule Scan Static Task",
        "\Microsoft\Windows\UpdateOrchestrator\USO_UxBroker",
        "\Microsoft\Windows\UpdateOrchestrator\UpdateModelTask",
        "\Microsoft\Windows\UpdateOrchestrator\MusUx_UpdateInterval",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot_AC",
        "\Microsoft\Windows\UpdateOrchestrator\Reboot_BAT",
        "\Microsoft\Windows\InstallService\ScanForUpdates",
        "\Microsoft\Windows\InstallService\ScanForUpdatesAsUser",
        "\Microsoft\Windows\WaaSMedic\PerformRemediation",
        "\Microsoft\Windows\WindowsUpdate\sih",
        "\Microsoft\Windows\WindowsUpdate\sihboot"
    )

    foreach ($task in $StatusTasks) {
        $lastSlash  = $task.LastIndexOf('\')
        $taskFolder = $task.Substring(0, $lastSlash + 1)
        $taskName   = $task.Substring($lastSlash + 1)

        $taskObj = Get-ScheduledTaskSafe -TaskPath $taskFolder -TaskName $taskName
        $hasDenyFile = Test-TaskFileDeny -TaskPath $task
        if (-not $taskObj) {
            if ($hasDenyFile) {
                Write-Host ("  {0,-55}" -f $task) -NoNewline
                Write-Host " (svc unavail)" -ForegroundColor DarkGray -NoNewline
                Write-Host "  FILE-DENY=YES" -ForegroundColor Red
                Record-Check -IsBlocked $true
                Record-Check -IsBlocked $true
            } else {
                Write-Host ("  {0,-55}" -f $task) -NoNewline
                Write-Host " not found (skipped)" -ForegroundColor DarkGray
            }
            continue
        }

        $state       = $taskObj.State
        $isDisabled  = ($state -eq 'Disabled')
        $denyDesc    = if ($hasDenyFile) { "FILE-DENY=YES" } else { "FILE-DENY=NO" }

        $fullyBlocked = $isDisabled -and $hasDenyFile
        $fullyEnabled = (-not $isDisabled) -and (-not $hasDenyFile)
        $stateCol     = if ($isDisabled) { 'Red' } else { 'Green' }
        $denyCol      = if ($hasDenyFile) { 'Red' } else { 'Green' }

        Write-Host ("  {0,-55}" -f $task) -NoNewline
        Write-Host " $state" -ForegroundColor $stateCol -NoNewline
        Write-Host "  $denyDesc" -ForegroundColor $denyCol

        Record-Check -IsBlocked $isDisabled
        Record-Check -IsBlocked $hasDenyFile
    }

    Write-Status "── WaaSMedic anti-resurrection hardening ─────────────────────────"
    $sys32 = "$env:SystemRoot\System32"
    $dllMissing = -not (Test-Path "$sys32\WaaSMedicSvc.dll")
    $dllBak     = Test-Path ("$sys32\WaaSMedicSvc.dll" + $script:WaaSMedicBackupSuffix)
    $binHardened = $dllMissing -and $dllBak
    $binDesc = if ($binHardened) { "DLL renamed + denied" } elseif ($dllMissing -and -not $dllBak) { "DLL missing (no backup)" } else { "DLL present (not hardened)" }
    $binCol  = if ($binHardened) { 'Red' } else { 'Green' }
    Write-Host ("  {0,-55}" -f "WaaSMedicSvc.dll") -NoNewline
    Write-Host " $binDesc" -ForegroundColor $binCol
    Record-Check -IsBlocked $binHardened

    $imgNulled = $false
    try {
        $imgVal = (Get-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Services\WaaSMedicSvc" -Name "ImagePath" -ErrorAction Stop).ImagePath
        $imgNulled = ($imgVal -match "WUBlockerNullified")
    } catch {}
    $imgDesc = if ($imgNulled) { "ImagePath nullified" } else { "ImagePath original" }
    $imgCol  = if ($imgNulled) { 'Red' } else { 'Green' }
    Write-Host ("  {0,-55}" -f "WaaSMedicSvc ImagePath") -NoNewline
    Write-Host " $imgDesc" -ForegroundColor $imgCol
    Record-Check -IsBlocked $imgNulled

    Write-Status "── UPFC + SIH anti-resurrection hardening ──────────────────────────"

    $upfcMissing = -not (Test-Path "$sys32\upfc.exe")
    $upfcBak     = Test-Path ("$sys32\upfc.exe" + $script:UpfcBackupSuffix)
    $upfcHardened = $upfcMissing -and $upfcBak
    $upfcDesc = if ($upfcHardened) { "Renamed + denied" } elseif ($upfcMissing -and -not $upfcBak) { "Missing (no backup)" } elseif (-not $upfcMissing) { "Present (NOT hardened)" } else { "Unknown" }
    $upfcCol  = if ($upfcHardened -or ($upfcMissing -and -not $upfcBak)) { 'Red' } else { 'Green' }
    Write-Host ("  {0,-55}" -f "upfc.exe") -NoNewline
    Write-Host " $upfcDesc" -ForegroundColor $upfcCol
    Record-Check -IsBlocked ($upfcMissing)

    $sihMissing = -not (Test-Path "$sys32\SIHClient.exe")
    $sihBak     = Test-Path ("$sys32\SIHClient.exe" + $script:UpfcBackupSuffix)
    $sihHardened = $sihMissing -and $sihBak
    $sihDesc = if ($sihHardened) { "Renamed + denied" } elseif ($sihMissing -and -not $sihBak) { "Missing (no backup)" } elseif (-not $sihMissing) { "Present (NOT hardened)" } else { "Unknown" }
    $sihCol  = if ($sihHardened -or ($sihMissing -and -not $sihBak)) { 'Red' } else { 'Green' }
    Write-Host ("  {0,-55}" -f "SIHClient.exe") -NoNewline
    Write-Host " $sihDesc" -ForegroundColor $sihCol
    Record-Check -IsBlocked ($sihMissing)

    $waasDir = "$env:SystemRoot\WaaS\Services"
    $xmlPatched = $false
    if (Test-Path $waasDir) {
        $xmlFiles = Get-ChildItem -Path $waasDir -Filter "*.xml" -ErrorAction SilentlyContinue
        if ($xmlFiles) {
            $anyDemand = $false
            foreach ($xf in $xmlFiles) {
                try {
                    $xContent = Get-Content -Path $xf.FullName -Raw -ErrorAction SilentlyContinue
                    if ($xContent -match 'start\s*=\s*"(demand|auto|delayedAuto)"') { $anyDemand = $true; break }
                } catch {}
            }
            $xmlPatched = -not $anyDemand
        } else {
            $xmlPatched = $true  
        }
    }
    $xmlDesc = if ($xmlPatched) { "Patched (disabled state)" } else { "Original" }
    $xmlCol  = if ($xmlPatched) { 'Red' } else { 'Green' }
    Write-Host ("  {0,-55}" -f "WaaS XML service definitions") -NoNewline
    Write-Host " $xmlDesc" -ForegroundColor $xmlCol
    Record-Check -IsBlocked $xmlPatched

    Write-Host ""
    Write-Host ("  Checks: {0} total — {1} blocked-state / {2} enabled-state" -f $script:cntTotal, $script:cntBlock, $script:cntEnable)
    Write-Host ""

    if ($script:cntBlock -eq $script:cntTotal -and $script:cntTotal -gt 0) {
        Write-Host "  Full block status: ██ UPDATES ARE FULLY BLOCKED ██" -ForegroundColor Red
    } elseif ($script:cntEnable -eq $script:cntTotal -and $script:cntTotal -gt 0) {
        Write-Host "  Full block status: ██ NOT BLOCKED (updates enabled) ██" -ForegroundColor Green
    } elseif ($script:cntBlock -gt $script:cntEnable) {
        Write-Host "  Full block status: MOSTLY BLOCKED ($script:cntBlock/$script:cntTotal items in blocked state)" -ForegroundColor Yellow
    } elseif ($script:cntEnable -gt $script:cntBlock) {
        Write-Host "  Full block status: MOSTLY ENABLED ($script:cntEnable/$script:cntTotal items in enabled state)" -ForegroundColor Yellow
    } else {
        Write-Host "  Full block status: PARTIALLY BLOCKED ($script:cntBlock/$script:cntTotal blocked, $script:cntEnable/$script:cntTotal enabled)" -ForegroundColor Yellow
    }
    Write-Host ""

    Show-ManualModeStatus
}

function Get-UserAction {
    Write-Host "Choose action:" -ForegroundColor Yellow
    Write-Host "  [M] Manual mode: no background downloads/installs (manual 'Check for updates' works)"
    Write-Host "  [A] Automatic mode: restore background updates (Windows default)"
    Write-Host "  [D] Disable Windows Updates completely (even manual installs)"
    Write-Host "  [E] Enable Windows Updates (lift the full block)"
    $choice = Read-Host "Enter M, A, D or E"
    switch ("$choice".ToUpper()) {
        'M' { return 'ManualMode' }
        'A' { return 'AutoMode' }
        'D' { return 'Disable' }
        'E' { return 'Enable'  }
        default {
            Write-Host "Invalid choice. Please enter M, A, D or E." -ForegroundColor Red
            return Get-UserAction
        }
    }
}

function Start-ServiceSafe {
    param(
        [Parameter(Mandatory=$true)][string]$Name,
        [int]$TimeoutSec = 25
    )

    try {
        Start-Service -Name $Name -ErrorAction Stop -WarningAction SilentlyContinue | Out-Null
    } catch {
        try {
            if ((Get-Service -Name $Name -ErrorAction Stop).Status -eq 'Running') { return $true }
        } catch {}
        throw
    }

    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        try {
            $s = Get-Service -Name $Name -ErrorAction Stop
            if ($s.Status -eq 'Running') { return $true }
            if ($s.Status -eq 'Stopped') { break }
        } catch { break }
        Start-Sleep -Milliseconds 250
    }
    return $false
}

Write-Host "==============================================================================" -ForegroundColor Cyan
Write-Host "                    Windows Update Blocker - PowerShell Edition               " -ForegroundColor Cyan
Write-Host "==============================================================================" -ForegroundColor Cyan
Write-Host ""

Show-CommunityLinks -Title "Community Links"
Show-CurrentStatus

if ($Action -eq "Status") {
    Stop-ScheduleServiceIfStarted
    return
}

if (-not $Action) { $Action = Get-UserAction }

# Каждый шаг в своём try: исключение в одном шаге не должно пропускать остальные
# (иначе, например, Enable оставил бы политики и задачи заблокированными)
function Invoke-Step {
    param([string]$Name)
    try { & $Name } catch {
        Write-ErrorMsg "Step '$Name' failed: $_"
        Write-Host "Stack trace: $($_.ScriptStackTrace)" -ForegroundColor Red
    }
}

try {
    if ($Action -eq "ManualMode") {
        Write-Host ""
        Write-Host "ACTION: MANUAL UPDATE MODE (no background downloads/installs)" -ForegroundColor Green
        Enable-ManualUpdateMode

    } elseif ($Action -eq "AutoMode") {
        Write-Host ""
        Write-Host "ACTION: AUTOMATIC UPDATES (Windows default)" -ForegroundColor Yellow
        Disable-ManualUpdateMode

    } elseif ($Action -eq "Disable") {
        Write-Host ""
        Write-Host "ACTION: DISABLE WINDOWS UPDATES" -ForegroundColor Red
        Show-CommunityLinks -Title "Community Links"

        Invoke-Step "Stop-UpdateServices"
        Invoke-Step "Disable-UpdateServices"
        Invoke-Step "Set-UpdateRegistryBlock"
        Invoke-Step "Disable-UpdateTasks"

        Write-Host ""
        Write-Host "==============================================================================" -ForegroundColor Red
        Write-Host "                    WINDOWS UPDATES HAVE BEEN DISABLED                        " -ForegroundColor Red
        Write-Host "==============================================================================" -ForegroundColor Red
        Write-Host ""
        Write-Host "To re-enable updates, run this script again and choose Enable." -ForegroundColor Yellow
        Show-CommunityLinks -Title "Community Links"

    } elseif ($Action -eq "Enable") {
        Write-Host ""
        Write-Host "ACTION: ENABLE WINDOWS UPDATES" -ForegroundColor Green
        Show-CommunityLinks -Title "Community Links"

        Invoke-Step "Enable-UpdateServices"
        Invoke-Step "Remove-UpdateRegistryBlock"
        Invoke-Step "Enable-UpdateTasks"

        if (Test-ManualModeFlag) {
            Write-Status "Manual update mode is ON — re-applying its policies (no background downloads, manual installs allowed)"
            try { Set-ManualModePolicies | Out-Null } catch { Write-ErrorMsg "Manual mode policies failed: $_" }
        }

        if ($script:InSafeMode) {
            Write-Status "Safe Mode detected — Windows Update services will start automatically after reboot into Normal Mode."
        } elseif ($script:ServicesMissingFromScm.Count -gt 0) {
            Write-Warn "Not loaded by the Service Control Manager until reboot: $($script:ServicesMissingFromScm -join ', ')"
            Write-Warn "REBOOT the PC — after that Windows Update works again."
        } else {
            Write-Status "Starting Windows Update services..."
            foreach ($svc in @("BITS", "wuauserv", "UsoSvc")) {
                try {
                    if (Start-ServiceSafe -Name $svc -TimeoutSec 35) {
                        Write-Success "Started service: $svc"
                    } else {
                        Write-Warn "Service start timed out (still not Running): $svc"
                    }
                } catch {
                    Write-Warn "Could not start service: $svc — $_"
                }
            }
        }

        Write-Host ""
        Write-Host "==============================================================================" -ForegroundColor Green
        Write-Host "                    WINDOWS UPDATES HAVE BEEN ENABLED                         " -ForegroundColor Green
        Write-Host "==============================================================================" -ForegroundColor Green
        Write-Host ""
        Write-Host "To disable updates again, run this script and choose Disable." -ForegroundColor Yellow
        Show-CommunityLinks -Title "Community Links"
    }
} catch {
    Write-ErrorMsg "An unexpected error occurred: $_"
    Write-Host "Stack trace: $($_.ScriptStackTrace)" -ForegroundColor Red
    Write-Host ""
    Write-Warn "Some steps may have partially applied. Check the output above for details."
    Write-Warn "Individual warnings ([!]) above are non-fatal — the script continued past them."
} finally {
    Stop-ScheduleServiceIfStarted
}

if ($Action -in @("Enable", "Disable")) {
    Write-Host "Script completed. A system restart is recommended for all changes to take full effect." -ForegroundColor Cyan
} else {
    Write-Host "Script completed. No restart is needed." -ForegroundColor Cyan
}
Write-Host ""