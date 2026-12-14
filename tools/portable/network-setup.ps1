$ErrorActionPreference = 'Stop'

$interactiveSetup = ![Console]::IsOutputRedirected -and ![Console]::IsInputRedirected
$summary = @()
$startRow = $null

function Write-Setup([string]$Text, [string]$Color = 'Gray', [switch]$Inline) {
    $paint = $interactiveSetup -and $null -eq $env:NO_COLOR
    if ($paint) {
        $old = [Console]::ForegroundColor
        [Console]::ForegroundColor = $Color
    }
    try {
        if ($Inline) { [Console]::Write($Text) } else { [Console]::WriteLine($Text) }
    } finally {
        if ($paint) { [Console]::ForegroundColor = $old }
    }
}

function Show-Step([string]$Title) {
    if ($interactiveSetup) {
        if ($null -eq $script:startRow) { $script:startRow = [Console]::CursorTop }
        $row = [Math]::Min($script:startRow, [Console]::CursorTop)
        $end = [Console]::CursorTop
        for ($i = $row; $i -le $end; $i++) {
            [Console]::SetCursorPosition(0, $i)
            [Console]::Write(' ' * ([Console]::BufferWidth - 1))
        }
        [Console]::SetCursorPosition(0, $row)
    }
    Write-Setup '  FXSERVER' Cyan -Inline
    Write-Setup "  /  $Title" White
    Write-Setup ''
}

function Show-Question([string]$Text) {
    while ($true) {
        Write-Setup "  $Text " White -Inline
        Write-Setup '(y/n): ' Cyan -Inline
        if ($interactiveSetup) {
            do { $answer = [string][Console]::ReadKey($true).KeyChar } until ($answer -in 'y','n')
        } else {
            $answer = [Console]::ReadLine()
            [Console]::WriteLine()
            if ($null -eq $answer) { exit 13 }
        }
        switch ($answer.Trim()) {
            'y' { return 'Yes' }
            'n' { return 'No' }
            default { Write-Setup 'Please enter y or n.' Yellow }
        }
    }
}

function Show-Notice([string]$Text, [string]$Color = 'Yellow') {
    $script:summary += [pscustomobject]@{ Text = $Text; Color = $Color }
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
        return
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
    if ($process.ExitCode -ne 0) { throw 'Could not create the Windows Firewall rule.' }
}

function Enable-PortForwarding($Gateway, [int]$Port, [string[]]$Protocols, [string]$State) {
    $added = @()
    try {
        if ($State -eq 'missing') {
            foreach ($protocol in $Protocols) {
                $current = Get-PortState $Gateway $Port @($protocol)
                if ($current -eq 'mapped') { continue }
                if ($current -ne 'missing') { throw 'The router configuration changed.' }
                [void]$Gateway.Table.Add($Port, $protocol, $Port, $Gateway.Address, $true, "FxServer-Rust $Port $protocol")
                $added += $protocol
            }
            if ((Get-PortState $Gateway $Port $Protocols) -ne 'mapped') { throw 'Could not verify UPnP forwarding.' }
        }
        Enable-PortFirewall $Port $Protocols
        if ($State -eq 'unknown') {
            Show-Notice "$Port   Firewall configured. Check router forwarding manually."
        } else {
            Show-Notice "$Port   Router and firewall configured. Test from another network." Green
        }
    } catch {
        $reason = $_.Exception.Message
        foreach ($protocol in $added) {
            try { $Gateway.Table.Remove($Port, $protocol) } catch { $reason += " Check the router for $Port/$protocol." }
        }
        Show-Notice "Could not configure port $Port. $reason" Red
    }
}

function Request-Port($Gateway, [string]$Service, [int]$Port, [string[]]$Protocols) {
    $title = "$Service  /  $Port $($Protocols -join '/')"
    Show-Step $title
    Write-Setup '  Checking port forwarding...' Cyan
    $state = Get-PortState $Gateway $Port $Protocols
    $status = switch ($state) {
        'mapped' { 'The router already forwards this port.' }
        'missing' { 'Port forwarding is incomplete.' }
        'unknown' { 'UPnP unavailable. Check router forwarding manually.' }
        'conflict' { 'Conflicting router rule. No changes made.' }
    }
    if ($Service -eq 'txAdmin') {
        Show-Step $title
        Write-Setup '  The panel uses unencrypted HTTP. Use HTTPS or a VPN for remote access.' Yellow
        Write-Setup '  Choose N to keep the panel on this computer.'
        Write-Setup ''
        if ((Show-Question 'Allow remote access to txAdmin (0.0.0.0)?') -ne 'Yes') { return $false }
    }
    if ($state -eq 'conflict') {
        Show-Notice "$Port   $status"
        return $true
    }
    if ($state -eq 'mapped' -and (Test-PortFirewall $Port $Protocols)) {
        Show-Notice "$Port   Router and firewall already configured." Green
        return $true
    }
    Show-Step $title
    Write-Setup "  $status" Yellow
    Write-Setup '  Windows may request administrator approval.'
    Write-Setup ''
    $action = if ($state -eq 'missing') {
        "Forward port $Port via UPnP and allow it through Windows Firewall?"
    } else {
        "Allow port $Port through Windows Firewall?"
    }
    if ((Show-Question $action) -eq 'Yes') {
        Show-Step $title
        Write-Setup '  Applying settings...' Cyan
        Enable-PortForwarding $Gateway $Port $Protocols $state
    } else {
        Show-Notice "$Port   No changes made. $status"
    }
    return $true
}

function Select-NetworkMode {
    Show-Step 'Network setup'
    Write-Setup '  Y   Online   ' Green -Inline
    Write-Setup '0.0.0.0      Allow other players to connect'
    Write-Setup '  N   Local    ' Cyan -Inline
    Write-Setup '127.0.0.1    Only this computer'
    Write-Setup ''
    $choice = Show-Question 'Run an online FiveM server?'
    if ($choice -eq 'No') { return 10 }
    if ($choice -ne 'Yes') { return 13 }
    Show-Step 'Network setup'
    Write-Setup '  Checking your router for UPnP support...' Cyan
    $gateway = Get-GatewayState
    [void](Request-Port $gateway 'FiveM' 30120 @('TCP','UDP'))
    if (Request-Port $gateway 'txAdmin' $DashboardPort @('TCP')) { return 12 }
    return 11
}

$mode = Select-NetworkMode
Show-Step 'Network settings'
$game = if ($mode -eq 10) { 'Local' } else { 'Online' }
$panel = if ($mode -eq 12) { 'Remote access enabled' } else { 'Local only' }
Write-Setup "  FiveM    $game     |    txAdmin    $panel" Green
foreach ($item in $summary) { Write-Setup "  $($item.Text)" $item.Color }
Write-Setup ''
exit $mode
