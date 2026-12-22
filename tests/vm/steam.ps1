# Steam и CS2 для тестовой машины: структура папок и файлы настроек в формате Steam, без самих программ.
# Программа меняет только реестр Steam и эти файлы. SteamID выдуманный.
$ErrorActionPreference = 'Stop'
$steam = 'C:\Program Files (x86)\Steam'
$user = "$steam\userdata\100000001"
$game = "$steam\steamapps\common\Counter-Strike Global Offensive"
foreach ($d in "$user\config", "$user\7\remote", "$user\730\local\cfg", "$game\game\bin\win64", "$game\game\csgo\cfg", "$steam\config") {
    New-Item -ItemType Directory -Force $d | Out-Null
}
Set-Content "$steam\steam.exe" '' -NoNewline
Set-Content "$game\game\bin\win64\cs2.exe" '' -NoNewline
$tab = "`t"
function Write-Vdf($path, $text) { [IO.File]::WriteAllText($path, ($text -replace '    ', $tab), [Text.UTF8Encoding]::new($false)) }

Write-Vdf "$steam\steamapps\libraryfolders.vdf" @"
"libraryfolders"
{
    "0"
    {
        "path"        "C:\\Program Files (x86)\\Steam"
        "label"        ""
        "apps"
        {
            "228980"        "0"
            "730"        "0"
        }
    }
}
"@
Write-Vdf "$steam\steamapps\appmanifest_730.acf" @"
"AppState"
{
    "appid"        "730"
    "name"        "Counter-Strike 2"
    "installdir"        "Counter-Strike Global Offensive"
    "StateFlags"        "4"
}
"@
Write-Vdf "$user\config\localconfig.vdf" @"
"UserLocalConfigStore"
{
    "system"
    {
        "EnableGameOverlay"        "1"
        "InGameOverlayScreenshotNotification"        "1"
        "InGameOverlayScreenshotPlaySound"        "1"
    }
    "streaming_v2"
    {
        "EnableStreaming"        "1"
    }
    "friends"
    {
        "SignIntoFriends"        "1"
    }
}
"@
Write-Vdf "$user\7\remote\sharedconfig.vdf" @"
"UserRoamingConfigStore"
{
    "Software"
    {
        "Valve"
        {
            "Steam"
            {
                "SteamDefaultDialog"        "#app_store"
            }
        }
    }
}
"@
Write-Vdf "$user\730\local\cfg\cs2_machine_convars.vcfg" @"
"config"
{
    "convars"
    {
        "cl_hud_color"        "0"
        "cl_radar_scale"        "0.700000"
        "cl_radar_always_centered"        "1"
        "cl_teamid_overhead_mode`$2"        "1"
        "fps_max"        "400"
        "snd_menumusic_volume"        "0.500000"
    }
}
"@
Write-Vdf "$user\730\local\cfg\cs2_video.txt" @"
"video.cfg"
{
    "Version"        "17"
    "VendorID"        "4318"
    "setting.defaultres"        "1920"
    "setting.defaultresheight"        "1080"
    "setting.fullscreen"        "1"
}
"@
Set-Content "$game\game\csgo\cfg\autoexec.cfg" "echo autoexec`r`n" -NoNewline
New-Item -Force HKCU:\Software\Valve\Steam | Out-Null
Set-ItemProperty HKCU:\Software\Valve\Steam SteamPath 'c:/program files (x86)/steam'
Set-ItemProperty HKCU:\Software\Valve\Steam SteamExe 'c:/program files (x86)/steam/steam.exe'
"Steam и CS2 подготовлены: $user"
