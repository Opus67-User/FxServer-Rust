$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms

function Show-Question([string]$Title, [string]$Text, [string]$Buttons = 'YesNo', [string]$Default = 'Button2') {
    [System.Windows.Forms.MessageBox]::Show($Text, $Title, $Buttons, 'Question', $Default).ToString()
}

function Show-Notice([string]$Text) {
    [void][System.Windows.Forms.MessageBox]::Show($Text, 'FxServer-Rust', 'OK', 'Information')
}

function Get-GatewayState {
    try {
        $route = Get-NetRoute -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0' |
            Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | Select-Object -First 1
        if (!$route) { return }
        $address = Get-NetIPAddress -AddressFamily IPv4 -InterfaceIndex $route.InterfaceIndex -AddressState Preferred |
            Where-Object { !$_.SkipAsSource } | Select-Object -First 1 -ExpandProperty IPAddress
        if (!$address) { return }
        $nat = New-Object -ComObject HNetCfg.NATUPnP
        $table = $nat.StaticPortMappingCollection
        if ($null -eq $table) { return }
        [pscustomobject]@{ Address = $address; Table = $table; Nat = $nat }
    } catch {
        Write-Host "UPnP: $($_.Exception.Message)"
    }
}

function Get-PortState($Gateway, [int]$Port, [string[]]$Protocols) {
    if (!$Gateway) { return 'unknown' }
    try {
        $missing = $false
        foreach ($protocol in $Protocols) {
            $entry = $Gateway.Table | Where-Object { $_.ExternalPort -eq $Port -and $_.Protocol -eq $protocol } | Select-Object -First 1
            if (!$entry) { $missing = $true; continue }
            if ($entry.InternalClient -ne $Gateway.Address -or $entry.InternalPort -ne $Port -or !$entry.Enabled) {
                return 'conflict'
            }
        }
        if ($missing) { return 'missing' }
        return 'mapped'
    } catch { return 'unknown' }
}

function Test-PortFirewall([int]$Port, [string[]]$Protocols) {
    try {
        foreach ($protocol in $Protocols) {
            $rule = Get-NetFirewallRule -Name "FxServer-Rust-$Port-$protocol" -PolicyStore ActiveStore -ErrorAction Stop
            $filter = $rule | Get-NetFirewallPortFilter
            if ($rule.Direction -ne 'Inbound' -or $rule.Enabled -ne 'True' -or $rule.Action -ne 'Allow' -or $filter.Protocol -ne $protocol -or $filter.LocalPort -ne "$Port") {
                return $false
            }
        }
        return $true
    } catch { return $false }
}

function Enable-PortFirewall([int]$Port, [string[]]$Protocols) {
    $settings = "[int]`$port=$Port; `$protocols='$($Protocols -join ',')' -split ',';"
    $body = {
        $ErrorActionPreference = 'Stop'
        $added = @()
        try {
            foreach ($protocol in $protocols) {
                $name = "FxServer-Rust-$port-$protocol"
                $rule = Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue
                if (!$rule) {
                    $rule = New-NetFirewallRule -Name $name -DisplayName "FxServer-Rust $port $protocol" -Direction Inbound -Enabled True -Action Allow -Protocol $protocol -LocalPort $port
                    $added += $name
                }
                $filter = $rule | Get-NetFirewallPortFilter
                if ($rule.Direction -ne 'Inbound' -or $rule.Enabled -ne 'True' -or $rule.Action -ne 'Allow' -or $filter.Protocol -ne $protocol -or $filter.LocalPort -ne "$port") {
                    throw "Firewall rule conflict: $name"
                }
            }
        } catch {
            foreach ($name in $added) { Remove-NetFirewallRule -Name $name -ErrorAction SilentlyContinue }
            exit 1
        }
        exit 0
    }
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($settings + $body.ToString()))
    $system = [Environment]::GetFolderPath('System')
    $shell = Join-Path $system 'WindowsPowerShell\v1.0\powershell.exe'
    $process = Start-Process -FilePath $shell -WorkingDirectory $system -ArgumentList "-NoProfile -NonInteractive -EncodedCommand $encoded" -Verb RunAs -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw 'A Windows tűzfalszabály létrehozása nem sikerült.' }
}

function Enable-PortForwarding($Gateway, [int]$Port, [string[]]$Protocols, [string]$State) {
    $added = @()
    try {
        if ($State -eq 'missing') {
            foreach ($protocol in $Protocols) {
                $current = Get-PortState $Gateway $Port @($protocol)
                if ($current -eq 'mapped') { continue }
                if ($current -ne 'missing') { throw 'A router beállítása megváltozott.' }
                [void]$Gateway.Table.Add($Port, $protocol, $Port, $Gateway.Address, $true, "FxServer-Rust $Port $protocol")
                $added += $protocol
            }
            if ((Get-PortState $Gateway $Port $Protocols) -ne 'mapped') { throw 'Az UPnP-átirányítás nem ellenőrizhető.' }
        }
        Enable-PortFirewall $Port $Protocols
        if ($State -eq 'unknown') {
            Show-Notice "A Windows tűzfal beállítva. A routeren kézzel ellenőrizd a portot ($Port, $($Protocols -join '/')). A külső elérés nem igazolt."
        } else {
            Show-Notice "A router és a Windows tűzfal beállítva ($Port, $($Protocols -join '/')). A külső elérést másik hálózatról ellenőrizd."
        }
    } catch {
        $reason = $_.Exception.Message
        foreach ($protocol in $added) {
            try { $Gateway.Table.Remove($Port, $protocol) } catch { $reason += " Ellenőrizd a routeren: $Port/$protocol." }
        }
        Show-Notice "A port beállítása nem sikerült ($Port). $reason"
    }
}

function Request-Port($Gateway, [string]$Service, [int]$Port, [string[]]$Protocols) {
    $state = Get-PortState $Gateway $Port $Protocols
    $title = "$Service - $Port $($Protocols -join '/')"
    $status = switch ($state) {
        'mapped' { 'A router már erre a gépre irányítja a portot.' }
        'missing' { 'A routeren hiányzik az átirányítás legalább egy protokollhoz.' }
        'unknown' { 'A router nem adott UPnP-választ. Ellenőrizd az átirányítást kézzel. A Windows tűzfal külön beállítható.' }
        'conflict' { 'A routeren ütköző szabály van. Nem írom felül.' }
    }
    if ($Service -eq 'txAdmin') {
        $message = "$status`n`nEngedélyezed a txAdmin webfelületet minden hálózati csatolón (0.0.0.0)?`nA panel HTTP-t használ. Nyilvános eléréshez használj HTTPS-t vagy VPN-t. Nem esetén csak ezen a gépen lesz elérhető."
        if ((Show-Question $title $message) -ne 'Yes') { return $false }
    }
    if ($state -eq 'mapped' -and (Test-PortFirewall $Port $Protocols)) {
        Write-Host "$title - UPnP and Windows Firewall rules found."
        return $true
    }
    if ($state -eq 'conflict') {
        Show-Notice "$title`n$status"
        return $true
    }
    $action = if ($state -eq 'missing') {
        "Szeretnéd, hogy megnyissam a $Service portját a routeren (UPnP) és a Windows tűzfalon?"
    } else {
        'Szeretnéd, hogy engedélyezzem a portot a Windows tűzfalon?'
    }
    if ($Service -eq 'FiveM') { $action += ' Így más játékosok is csatlakozhatnak a megfelelő hálózati beállításokkal.' }
    if ((Show-Question $title "$status`n`n$action`nEhhez a Windows rendszergazdai jóváhagyást kérhet.") -eq 'Yes') {
        Enable-PortForwarding $Gateway $Port $Protocols $state
    }
    return $true
}

function Select-NetworkMode {
    $choice = Show-Question 'FxServer-Rust - Hálózati mód' "Online szervert szeretnél indítani?`n`nIgen - ONLINE (0.0.0.0), minden IPv4 hálózati csatolón.`nNem - LOCAL (127.0.0.1), csak ezen a gépen.`nMégse - kilépés." 'YesNoCancel' 'Button1'
    if ($choice -eq 'No') { return 10 }
    if ($choice -ne 'Yes') { return 13 }
    $gateway = Get-GatewayState
    [void](Request-Port $gateway 'FiveM' 30120 @('TCP','UDP'))
    if (Request-Port $gateway 'txAdmin' $DashboardPort @('TCP')) { return 12 }
    return 11
}

exit (Select-NetworkMode)
