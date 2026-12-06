# =====================================================================
#  Раздел «Приложения и службы»
# =====================================================================

Add-KzTweak @{
    Id = 'tool.services'; Section = 'apps'; Kind = 'Tool'; Impact = 'Среднее'; NoRevert = $true
    Title = 'Службы Windows'
    Description = 'Интерактивная таблица служб: F5 отмечает рекомендованные к отключению, F8 применяет, отдельную службу можно перевести в «Вручную», «Авто» или «Отключена». Автор LLC: отключать нужно только службы, которые тратят процессор (процессы, системные потоки, ISR/DPC) или точно не нужны — число процессов и занятая ими память на производительность не влияют. Вкладка «Исправления» возвращает наборы служб, если что-то перестало работать (Bluetooth, камера, Windows Hello, VPN, поиск).'
    Choices = @(@{ Key = 'open'; Label = 'Открыть таблицу служб'; Recommended = $true; Apply = { [void](Invoke-KzScript 'Services.ps1') } })
}

Add-KzTweak @{
    Id = 'tool.removeapps'; Section = 'apps'; Kind = 'Tool'; Impact = 'Низкое'; Tags = @('Необратимо'); NoRevert = $true
    Title = 'Удалить встроенные приложения, Edge и OneDrive'
    Description = 'Глубокое удаление UWP-приложений (Xbox, новости, погода, Outlook и др.), Microsoft Edge (WebView2 для игр и лаунчеров остаётся) и OneDrive. Microsoft Store, установщик приложений, Терминал, Блокнот, «Ножницы», кодеки и панели драйверов (NVIDIA, AMD, Intel, Realtek) сохраняются. Само по себе неиспользуемое приложение FPS не отнимает — выигрыш в том, что исчезают их фоновые задачи и обновления. Вернуть приложения можно только из Store.'
    Choices = @(
        @{ Key = 'keep'; Label = 'Удалить, но оставить Калькулятор, Фотографии, Paint, Камеру и Часы'; Recommended = $true; Apply = { [void](Invoke-KzScript 'RemoveApps.ps1' @('-KeepBasics')) } }
        @{ Key = 'all'; Label = 'Удалить всё, включая Калькулятор, Фотографии и Paint'; Apply = { [void](Invoke-KzScript 'RemoveApps.ps1') } }
    )
}

Add-KzTweak @{
    Id = 'tool.installapps'; Section = 'apps'; Kind = 'Tool'; Impact = ''; NoRevert = $true; Screen = 'Show-KzInstallApps'
    Title = 'Скачивание программ'
    Description = 'Скачивает установщики в папку MyProgramsEXE: Chrome, Steam, Faceit AC, 7-Zip, NVCleanstall, Autoruns, NVIDIA Profile Inspector, Visual C++ AIO и другие. Большие файлы качаются в 8 потоков.'
}

Add-KzTweak @{
    Id = 'tool.autoruns'; Section = 'apps'; Kind = 'Tool'; Impact = 'Среднее'; NoRevert = $true
    Title = 'Автозагрузка (Autoruns)'
    Description = 'Рекомендация автора LLC: в Autoruns отключите автозапуск ненужных программ (вкладки Logon, Scheduled Tasks, Services), чтобы они не тратили циклы процессора в фоне. Системные записи Microsoft не трогайте — включите Options → Hide Windows Entries. Галочка снимается без удаления, её можно вернуть.'
    Note = {
        $exe = Join-Path (Get-KzProgramsDir) 'Autoruns\Autoruns64.exe'
        if (Test-Path -LiteralPath $exe) { 'Autoruns скачан.' } else { 'Autoruns ещё не скачан — будет скачан автоматически.' }
    }
    Choices = @(
        @{ Key = 'open'; Label = 'Открыть Autoruns'; Recommended = $true
            Apply = {
                $exe = Join-Path (Get-KzProgramsDir) 'Autoruns\Autoruns64.exe'
                if (-not (Test-Path -LiteralPath $exe)) { [void](Invoke-KzScript 'InstallApps.ps1' @('12')) }
                if (-not (Test-Path -LiteralPath $exe)) { throw 'Не удалось скачать Autoruns.' }
                Invoke-KzAction 'Запуск Autoruns' { Start-Process -FilePath $exe -ArgumentList '-accepteula' }
            } }
    )
}
