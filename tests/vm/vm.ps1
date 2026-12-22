<#
Тестовая виртуальная машина Windows 11 (Hyper-V). Здесь программа работает в режиме Live и по-настоящему
меняет систему, а компьютер разработчика остаётся нетронутым. Порядок проверки описан в AGENTS.md.

  .\vm.ps1 create                    создать машину из C:\KazumaTestVM\image\win11.esd и сделать снимок clean
  .\vm.ps1 reset [снимок]            вернуть машину к снимку (по умолчанию clean) и дождаться рабочего стола
  .\vm.ps1 save <снимок>             запомнить текущее состояние
  .\vm.ps1 run "<команда>"           выполнить PowerShell внутри машины от имени администратора
  .\vm.ps1 desk "<файл>" ["<арг>"]   запустить программу на рабочем столе машины (видна на снимке экрана)
  .\vm.ps1 put <файл> [папка]        скопировать файл в машину (по умолчанию C:\Test)
  .\vm.ps1 get <файл в машине> <куда>
  .\vm.ps1 shot <файл.png>           снимок экрана; работает в безопасном режиме и на синем экране
  .\vm.ps1 click <x> <y>             щелчок мышью в координатах снимка экрана
  .\vm.ps1 scroll <x> <y> -C:<шагов> колесо мыши: минус — вниз
  .\vm.ps1 type "<текст>" | key <код> ввод с клавиатуры, код клавиши Windows (13 — Enter)
  .\vm.ps1 wait                      дождаться рабочего стола | state, start, stop, remove
#>
param([Parameter(Mandatory)][string]$Do, [string]$A, [string]$B, [string]$C)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$Name = 'KazumaTest'; $Root = 'C:\KazumaTestVM'
$W = 1440; $H = 900
$User = 'Tester'; $Pass = 'Test-1234'   # учётная запись существует только внутри тестовой машины
$Cred = [pscredential]::new($User, (ConvertTo-SecureString $Pass -AsPlainText -Force))

if ((Get-Service vmms).Status -ne 'Running') { foreach ($i in 1..3) { & sc.exe start vmms | Out-Null; Start-Sleep 3; if ((Get-Service vmms).Status -eq 'Running') { break } } }

function Vm-Wmi($class) {
    $vm = Get-CimInstance -Namespace root\virtualization\v2 -ClassName Msvm_ComputerSystem -Filter "ElementName='$Name'"
    Get-CimAssociatedInstance -InputObject $vm -ResultClassName $class | Select-Object -First 1
}
function Invoke-Guest([scriptblock]$Script, [object[]]$Arguments) { Invoke-Command -VMName $Name -Credential $Cred -ScriptBlock $Script -ArgumentList $Arguments }
function Wait-Desktop([int]$Seconds = 420) {
    $end = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $end) {
        # При первом запуске Проводник работает и под служебной учётной записью, а при входе появляется раньше панели задач
        try { if (Invoke-Guest { param($u) [bool](Get-Process explorer -IncludeUserName -ErrorAction SilentlyContinue | Where-Object { $_.UserName -like "*\$u" -and $_.StartTime -lt (Get-Date).AddSeconds(-8) }) } @($User)) { return } } catch { }
        Start-Sleep 3
    }
    throw "Рабочий стол машины не появился за $Seconds с"
}
function Move-Pointer($x, $y) {
    $m = Vm-Wmi Msvm_SyntheticMouse
    Invoke-CimMethod -InputObject $m -MethodName SetAbsolutePosition -Arguments @{ horizontalPosition = [int]$x; verticalPosition = [int]$y } | Out-Null
    $m
}

switch ($Do) {
    'create' {
        if (Get-VM $Name -ErrorAction SilentlyContinue) { throw "Машина $Name уже есть" }
        $vhd = "$Root\$Name.vhdx"
        New-VHD -Path $vhd -SizeBytes 80GB -Dynamic | Out-Null
        $disk = Mount-VHD $vhd -Passthru | Get-Disk
        try {
            Initialize-Disk $disk.Number -PartitionStyle GPT
            $efi = New-Partition $disk.Number -Size 260MB -GptType '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}' -AssignDriveLetter
            Format-Volume -Partition $efi -FileSystem FAT32 -Confirm:$false | Out-Null
            $win = New-Partition $disk.Number -UseMaximumSize -AssignDriveLetter
            Format-Volume -Partition $win -FileSystem NTFS -NewFileSystemLabel Windows -Confirm:$false | Out-Null
            $index = (Get-WindowsImage -ImagePath "$Root\image\win11.esd" | Where-Object ImageName -match '(Профессиональная|Pro)$' | Select-Object -First 1).ImageIndex
            Expand-WindowsImage -ImagePath "$Root\image\win11.esd" -Index $index -ApplyPath "$($win.DriveLetter):\" | Out-Null
            & bcdboot.exe "$($win.DriveLetter):\Windows" /s "$($efi.DriveLetter):" /f UEFI | Out-Null
            New-Item -ItemType Directory -Force "$($win.DriveLetter):\Windows\Panther" | Out-Null
            Copy-Item "$PSScriptRoot\unattend.xml" "$($win.DriveLetter):\Windows\Panther\unattend.xml"
        } finally { Dismount-VHD $vhd }
        New-VM -Name $Name -Generation 2 -VHDPath $vhd -MemoryStartupBytes 4GB -Path $Root | Out-Null
        Set-VM $Name -ProcessorCount 4 -StaticMemory -AutomaticCheckpointsEnabled $false -CheckpointType Standard -AutomaticStartAction Nothing -AutomaticStopAction TurnOff
        Set-VMVideo $Name -HorizontalResolution $W -VerticalResolution $H -ResolutionType Single
        Start-VM $Name
        Wait-Desktop 1200
    }
    'reset' {
        if (-not $A) { $A = 'clean' }
        Restore-VMCheckpoint -VMName $Name -Name $A -Confirm:$false
        if ((Get-VM $Name).State -ne 'Running') { Start-VM $Name }
        Wait-Desktop
    }
    'save' {
        Get-VMCheckpoint -VMName $Name -Name $A -ErrorAction SilentlyContinue | Remove-VMCheckpoint
        Checkpoint-VM $Name -SnapshotName $A
    }
    'run' { Invoke-Guest { param($c) [Console]::OutputEncoding = [Text.Encoding]::UTF8; Invoke-Expression $c 2>&1 | Out-String -Width 220 } @($A) }
    'desk' {
        # Программа запускается в сеансе пользователя с полными правами, как после согласия в окне UAC
        Invoke-Guest {
            param($file, $arguments, $user)
            $a = if ($arguments) { New-ScheduledTaskAction -Execute $file -Argument $arguments -WorkingDirectory (Split-Path $file) } else { New-ScheduledTaskAction -Execute $file -WorkingDirectory (Split-Path $file) }
            $p = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
            $s = New-ScheduledTaskSettingsSet -ExecutionTimeLimit 0 -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
            Register-ScheduledTask KazumaDesk -Action $a -Principal $p -Settings $s -Force | Out-Null
            Start-ScheduledTask KazumaDesk
        } @($A, $B, $User)
    }
    'put' {
        if (-not $B) { $B = 'C:\Test' }
        $s = New-PSSession -VMName $Name -Credential $Cred
        try { Invoke-Command $s { param($d) New-Item -ItemType Directory -Force $d | Out-Null } -ArgumentList $B; Copy-Item $A $B -ToSession $s -Recurse -Force } finally { Remove-PSSession $s }
    }
    'get' { $s = New-PSSession -VMName $Name -Credential $Cred; try { Copy-Item $A $B -FromSession $s -Recurse -Force } finally { Remove-PSSession $s } }
    'shot' {
        $service = Get-CimInstance -Namespace root\virtualization\v2 -ClassName Msvm_VirtualSystemManagementService
        $vm = Get-CimInstance -Namespace root\virtualization\v2 -ClassName Msvm_ComputerSystem -Filter "ElementName='$Name'"
        # Снимок не может быть больше текущего разрешения: в безопасном режиме оно 1024×768
        $head = Get-CimAssociatedInstance -InputObject $vm -ResultClassName Msvm_VideoHead | Select-Object -First 1
        if ($head.CurrentHorizontalResolution -gt 0) { $W = [int]$head.CurrentHorizontalResolution; $H = [int]$head.CurrentVerticalResolution }
        $r = Invoke-CimMethod -InputObject $service -MethodName GetVirtualSystemThumbnailImage -Arguments @{ TargetSystem = $vm; WidthPixels = [uint16]$W; HeightPixels = [uint16]$H }
        if (-not $r.ImageData) { throw "Экран машины недоступен (код $($r.ReturnValue))" }
        Add-Type -AssemblyName System.Drawing
        $image = [Drawing.Bitmap]::new($W, $H, [Drawing.Imaging.PixelFormat]::Format16bppRgb565)
        $bits = $image.LockBits([Drawing.Rectangle]::new(0, 0, $W, $H), 'WriteOnly', $image.PixelFormat)
        [Runtime.InteropServices.Marshal]::Copy([byte[]]$r.ImageData, 0, $bits.Scan0, $W * $H * 2)
        $image.UnlockBits($bits); $image.Save($A, [Drawing.Imaging.ImageFormat]::Png); $image.Dispose()
    }
    'click' { $m = Move-Pointer $A $B; Start-Sleep -Milliseconds 120; Invoke-CimMethod -InputObject $m -MethodName ClickButton -Arguments @{ buttonIndex = [uint32]1 } | Out-Null }
    'scroll' {
        $m = Move-Pointer $A $B
        foreach ($i in 1..[Math]::Abs([int]$C)) { Invoke-CimMethod -InputObject $m -MethodName SetScrollPosition -Arguments @{ scrollPositionDelta = [int](120 * [Math]::Sign([int]$C)) } | Out-Null; Start-Sleep -Milliseconds 40 }
    }
    'type' { Invoke-CimMethod -InputObject (Vm-Wmi Msvm_Keyboard) -MethodName TypeText -Arguments @{ asciiText = $A } | Out-Null }
    'key' { Invoke-CimMethod -InputObject (Vm-Wmi Msvm_Keyboard) -MethodName TypeKey -Arguments @{ keyCode = [uint32]$A } | Out-Null }
    'wait' { Wait-Desktop }
    'state' { Get-VM $Name | Select-Object Name, State, Uptime, Heartbeat, MemoryAssigned | Format-List; Get-VMCheckpoint -VMName $Name | Select-Object Name, CreationTime | Format-Table -AutoSize }
    'start' { Start-VM $Name; Wait-Desktop }
    'stop' { Stop-VM $Name -TurnOff -Force }
    'remove' { Stop-VM $Name -TurnOff -Force -ErrorAction SilentlyContinue; Remove-VM $Name -Force; "Машина удалена. Файлы остались в $Root" }
    default { throw "Неизвестная команда: $Do" }
}
