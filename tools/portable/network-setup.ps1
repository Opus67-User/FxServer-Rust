$ErrorActionPreference = 'Stop'

function Show-Question([string]$Text) {
    while ($true) {
        [Console]::Write("$Text (y/n): ")
        $answer = [Console]::ReadLine()
        if ($null -eq $answer) { exit 13 }
        switch ($answer.Trim()) {
            'y' { return 'Yes' }
            'n' { return 'No' }
            default { [Console]::WriteLine('Please enter y or n.') }
        }
    }
}

function Show-Notice([string]$Text) {
    [Console]::WriteLine($Text)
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
            Show-Notice "Windows Firewall configured. Check the router manually for port $Port ($($Protocols -join '/')). External access is unverified."
        } else {
            Show-Notice "Router and Windows Firewall configured for port $Port ($($Protocols -join '/')). Test access from another network."
        }
    } catch {
        $reason = $_.Exception.Message
        foreach ($protocol in $added) {
            try { $Gateway.Table.Remove($Port, $protocol) } catch { $reason += " Check the router for $Port/$protocol." }
        }
        Show-Notice "Could not configure port $Port. $reason"
    }
}

function Request-Port($Gateway, [string]$Service, [int]$Port, [string[]]$Protocols) {
    $state = Get-PortState $Gateway $Port $Protocols
    $title = "$Service - $Port $($Protocols -join '/')"
    $status = switch ($state) {
        'mapped' { 'The router already forwards this port to this computer.' }
        'missing' { 'Port forwarding is missing for at least one protocol.' }
        'unknown' { 'UPnP unavailable. Check port forwarding on the router manually.' }
        'conflict' { 'The router has a conflicting rule. It will be left unchanged.' }
    }
    Show-Notice "$title - $status"
    if ($Service -eq 'txAdmin') {
        Show-Notice 'txAdmin uses unencrypted HTTP. Use HTTPS or a VPN for remote access.'
        if ((Show-Question 'Allow remote access to txAdmin on all interfaces (0.0.0.0)?') -ne 'Yes') { return $false }
    }
    if ($state -eq 'conflict') { return $true }
    if ($state -eq 'mapped' -and (Test-PortFirewall $Port $Protocols)) {
        Show-Notice "$title - Windows Firewall rules found."
        return $true
    }
    $action = if ($state -eq 'missing') {
        "Forward port $Port for $Service on the router (UPnP) and allow it through Windows Firewall?"
    } else {
        "Allow port $Port for $Service through Windows Firewall?"
    }
    Show-Notice 'Windows may request administrator approval.'
    if ((Show-Question $action) -eq 'Yes') {
        Enable-PortForwarding $Gateway $Port $Protocols $state
    }
    return $true
}

function Select-NetworkMode {
    Show-Notice 'Online (0.0.0.0) allows other players to connect. Local (127.0.0.1) only allows this computer.'
    $choice = Show-Question 'Run an online FiveM server? Choose n for local play.'
    if ($choice -eq 'No') { return 10 }
    if ($choice -ne 'Yes') { return 13 }
    $gateway = Get-GatewayState
    [void](Request-Port $gateway 'FiveM' 30120 @('TCP','UDP'))
    if (Request-Port $gateway 'txAdmin' $DashboardPort @('TCP')) { return 12 }
    return 11
}

exit (Select-NetworkMode)
