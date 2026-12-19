[CmdletBinding()]
param(
    [string]$ServerAddress = '127.0.0.1:30120',
    [string]$ClientLogDirectory,
    [string]$LaunchFiveM,
    [ValidateRange(1, 100000)]
    [int]$ExpectedGameBuild,
    [ValidateRange(1, 600)]
    [int]$TimeoutSeconds = 120,
    [switch]$VerifyEntities,
    [switch]$VerifyDriving,
    [switch]$VerifyPistol,
    [switch]$VerifyPistolDamage,
    [switch]$VerifyClothing,
    [switch]$VerifyLuaGameplay,
    [ValidateSet('Fixed', 'Big')]
    [string]$ExpectedSlotMode
)

$ErrorActionPreference = 'Stop'

function Get-LegacyClient {
    param([int]$Port, [string]$LogDirectory, [hashtable]$Replacing)

    $isSecond = $Port -eq 29300
    $label = if ($isSecond) { 'Secondary FiveM client' } else { 'Primary FiveM client' }
    $listeners = @(Get-NetTCPConnection -LocalAddress '127.0.0.1' -LocalPort $Port -State Listen -ErrorAction SilentlyContinue)
    if ($Replacing -and !$listeners.Count) { return }
    if ($listeners.Count -ne 1) {
        throw "$label requires one loopback DevCon listener on port $Port."
    }
    $process = Get-Process -Id $listeners[0].OwningProcess -ErrorAction SilentlyContinue
    if ($Replacing -and (!$process -or $process.Id -eq $Replacing.Process.Id)) { return }
    $mode = if ($isSecond) { 'cl2_' } else { '' }
    if ($process.ProcessName -notmatch "^FiveM_${mode}(b[0-9]+)_GTAProcess$" -or !$process.Path) {
        throw "$label DevCon listener is not owned by the expected GTA V Legacy process."
    }
    if ($ExpectedGameBuild -and $Matches[1] -ne "b$ExpectedGameBuild") {
        throw "$label is running $($Matches[1]); expected b$ExpectedGameBuild."
    }
    if ($Replacing -and ($process.Path -ne $Replacing.Executable -or $process.StartTime -le $Replacing.Started)) {
        throw "$label build switch did not start a matching game process."
    }
    $tag = "${mode}$($Matches[1])_GTAProcess"
    $tag = $tag.Substring(0, [Math]::Min(14, $tag.Length))
    if (!$LogDirectory) {
        $appDirectory = [IO.FileInfo]::new($process.Path).Directory.Parent.Parent.Parent
        $LogDirectory = Join-Path $appDirectory.FullName 'logs'
    }
    $candidates = Get-ChildItem -LiteralPath $LogDirectory -File -Filter 'CitizenFX_log_*.log' |
        Where-Object { $_.CreationTimeUtc -ge $process.StartTime.ToUniversalTime().AddMinutes(-5) } |
        Sort-Object CreationTimeUtc -Descending
    $tagPattern = '\]\s+\[' + [regex]::Escape($tag) + '\]'
    $log = $candidates | Where-Object {
        (!$Replacing -or ($_.FullName -ne $Replacing.Log -and $_.CreationTimeUtc -gt $Replacing.LogCreated)) -and
            (Select-String -LiteralPath $_.FullName -Pattern $tagPattern -Quiet)
    } | Select-Object -First 1
    if ($Replacing -and !$log) { return }
    if (!$log) {
        throw "$label has no matching CitizenFX log for this process."
    }
    @{
        Label = $label
        Port = $Port
        Process = $process
        Executable = $process.Path
        Started = $process.StartTime
        Log = $log.FullName
        LogCreated = $log.CreationTimeUtc
        Offset = if ($Replacing) { 0 } else { $log.Length }
        Switching = $false
        Replaced = [bool]$Replacing
        Stage = 'waiting for connect'
        PlayerId = 0
        SlotId = $null
        Observed = [System.Collections.Generic.HashSet[int]]::new()
        Measurements = @{}
    }
}

function Invoke-ClientCommand {
    param([hashtable]$Client, [string]$Command, [Diagnostics.Stopwatch]$Measure)

    $Client.Process.Refresh()
    $listener = @(Get-NetTCPConnection -LocalAddress '127.0.0.1' -LocalPort $Client.Port -State Listen -ErrorAction SilentlyContinue)
    if ($Client.Process.HasExited -or $listener.Count -ne 1 -or $listener[0].OwningProcess -ne $Client.Process.Id) {
        throw "$($Client.Label) stopped owning the DevCon listener."
    }
    $payload = [Text.Encoding]::ASCII.GetBytes($Command)
    $frame = [byte[]]::new(13 + $payload.Length)
    [Text.Encoding]::ASCII.GetBytes('CMND').CopyTo($frame, 0)
    $frame[5] = 211
    [BitConverter]::GetBytes([Net.IPAddress]::HostToNetworkOrder($frame.Length)).CopyTo($frame, 6)
    $payload.CopyTo($frame, 12)

    $socket = [Net.Sockets.TcpClient]::new()
    try {
        $socket.Connect('127.0.0.1', $Client.Port)
        $stream = $socket.GetStream()
        if ($Measure) { $Measure.Restart() }
        $stream.Write($frame, 0, $frame.Length)
    } finally {
        $socket.Dispose()
    }
}

function Read-NewClientLog {
    param([hashtable]$Client)

    $file = [IO.File]::Open($Client.Log, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
    try {
        if ($file.Length -lt $Client.Offset) {
            throw "$($Client.Label) log changed during the test."
        }
        $file.Position = $Client.Offset
        $chunk = [byte[]]::new([int][Math]::Min($file.Length - $file.Position, 1048576))
        if (!$chunk.Length) { return }
        $count = $file.Read($chunk, 0, $chunk.Length)
        if (!$count) { return }
        $end = [Array]::LastIndexOf($chunk, [byte]10, $count - 1, $count)
        if ($end -lt 0) { return }
        $Client.Offset += $end + 1
        [Text.Encoding]::UTF8.GetString($chunk, 0, $end + 1) -split '\r?\n'
    } finally {
        $file.Dispose()
    }
}

function Update-ClientState {
    param([hashtable]$Client)

    foreach ($line in (Read-NewClientLog -Client $Client)) {
        switch -Regex ($line) {
            '/ Switching from build [0-9]+ to build ([0-9]+) \(exe ([0-9]+)\)\.\.\.\s*$' {
                if (!$ExpectedGameBuild -or [int]$Matches[1] -ne $ExpectedGameBuild -or
                    [int]$Matches[2] -ne $ExpectedGameBuild -or $Client.Replaced -or
                    $Client.PlayerId -or $null -ne $Client.SlotId) {
                    throw "$($Client.Label) reported an unexpected game build switch."
                }
                $Client.Switching = $true
                $Client.Stage = "switching to build $ExpectedGameBuild"
            }
            'OnConnectionProgress: Handshaking with server\.\.\.' {
                $Client.Stage = 'HTTP handshake'
            }
            'Received connectOK: ServerID ([0-9]+), SlotID ([0-9]+), HostID ([0-9]+)' {
                $Client.Switching = $false
                $Client.SlotId = [int]$Matches[2]
                $Client.Stage = "ENet connected as player $($Matches[1]) in slot $($Matches[2]) with host $($Matches[3])"
            }
            'HostState transitioning from HS_[A-Z_]+ to (HS_[A-Z_]+)' {
                $Client.Stage = $Matches[1]
            }
            '\[FxServer-Rust\] Local player spawned at Legion Square \(server ID ([0-9]+)\)' {
                $Client.PlayerId = [int]$Matches[1]
                $Client.Stage = "spawned as player $($Client.PlayerId)"
            }
            '\[FxServer-Rust\] Player ([0-9]+) observed remote player ([0-9]+)' {
                if ([int]$Matches[1] -eq $Client.PlayerId) {
                    [void]$Client.Observed.Add([int]$Matches[2])
                }
            }
            'ONESYNC-LUA\|unexpected\|(.+)$' {
                throw "$($Client.Label) reported Lua gameplay probe failure: $($Matches[1])."
            }
            'ONESYNC-LUA\|([a-z-]+)\|(.+)$' {
                $Client.Measurements["lua-$($Matches[1])"] = $Matches[2].Trim()
            }
            '\[OneSync probe\] ([a-z-]+) (.+)$' {
                $Client.Measurements[$Matches[1]] = $Matches[2].Trim()
            }
            '\[FxServer-Rust\] Spawn model did not load' {
                throw "$($Client.Label) could not load its spawn model."
            }
            '\[FxServer-Rust\] Local player spawn could not be verified' {
                throw "$($Client.Label) reported an unverified spawn."
            }
            'Process crash captured' {
                throw "$($Client.Label) reported a crash after $($Client.Stage)."
            }
            'finalizing disconnect|server connection timed out' {
                throw "$($Client.Label) disconnected after $($Client.Stage)."
            }
            'OnConnectionError:' {
                throw "$($Client.Label) reported a connection error after $($Client.Stage)."
            }
        }
    }

    $Client.Process.Refresh()
    if ($Client.Process.HasExited) {
        if ($Client.Switching) {
            $next = Get-LegacyClient -Port $Client.Port -LogDirectory (Split-Path -Parent $Client.Log) -Replacing $Client
            if ($next) {
                foreach ($key in $next.Keys) { $Client[$key] = $next[$key] }
                $Client.Stage = "restarted on build $ExpectedGameBuild"
            }
            return
        }
        throw "$($Client.Label) exited after $($Client.Stage)."
    }
}

function Read-ProbeMeasurement {
    param([hashtable]$Client, [string]$Name, [string]$Pattern)

    $value = $Client.Measurements[$Name]
    if ($value -and $value -notmatch $Pattern) {
        throw "$($Client.Label) reported $Name = $value."
    }
    return $value
}

function Wait-ClientCondition {
    param([hashtable[]]$Clients, [scriptblock]$Condition, [string]$Expected)

    $elapsed = [Diagnostics.Stopwatch]::StartNew()
    do {
        foreach ($client in $Clients) { Update-ClientState -Client $client }
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 250
    } while ($elapsed.Elapsed.TotalSeconds -lt $TimeoutSeconds)
    $stages = ($Clients | ForEach-Object { "$($_.Label) at $($_.Stage)" }) -join ', '
    throw "Timed out waiting for $Expected. Last stages: $stages."
}

$gameAddress = $null
if (![Net.IPEndPoint]::TryParse($ServerAddress, [ref]$gameAddress) -or
    ![Net.IPAddress]::IsLoopback($gameAddress.Address) -or $gameAddress.Port -eq 0) {
    throw 'ServerAddress must be a loopback IP endpoint with a nonzero port.'
}
$probes = @($VerifyEntities, $VerifyDriving, $VerifyPistol, $VerifyPistolDamage, $VerifyClothing, $VerifyLuaGameplay)
if ($probes.Where({ $_ }).Count -gt 0 -and $ExpectedGameBuild -ne 3889) {
    throw 'OneSync probes require -ExpectedGameBuild 3889.'
}
if ($probes.Where({ $_ }).Count -gt 1) {
    throw 'Run each probe in a separate session.'
}

if ($LaunchFiveM) {
    $exe = Get-Item -LiteralPath $LaunchFiveM
    if ($exe.Name -ne 'FiveM.exe' -or $exe.PSIsContainer) {
        throw 'LaunchFiveM requires the installed FiveM.exe.'
    }
    if (Get-Process -Name FiveM,FiveM*GTAProcess -ErrorAction SilentlyContinue) {
        throw 'FiveM is already running. Omit -LaunchFiveM to use existing clients.'
    }
    foreach ($port in 29200,29300) {
        $options = @{ FilePath = $exe.FullName; WorkingDirectory = $exe.DirectoryName }
        if ($port -eq 29300) { $options.ArgumentList = '-cl2' }
        Start-Process @options
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            if ($timer.Elapsed.TotalSeconds -ge $TimeoutSeconds) {
                throw "FiveM did not finish initialization on port $port."
            }
            Start-Sleep -Milliseconds 500
            if (Get-NetTCPConnection -LocalAddress '127.0.0.1' -LocalPort $port -State Listen -ErrorAction SilentlyContinue) {
                $client = Get-LegacyClient -Port $port -LogDirectory $ClientLogDirectory
                if (Select-String -LiteralPath $client.Log -SimpleMatch 'Done running INIT_CORE init functions!' -Quiet) { break }
            }
        } while ($true)
    }
}

$first = Get-LegacyClient -Port 29200 -LogDirectory $ClientLogDirectory
$second = Get-LegacyClient -Port 29300 -LogDirectory $ClientLogDirectory
if ($first.Process.Id -eq $second.Process.Id -or $first.Log -eq $second.Log) {
    throw 'The test requires two distinct FiveM game processes and log files.'
}

Invoke-ClientCommand -Client $first -Command "connect $gameAddress"
Wait-ClientCondition -Clients @($first) -Condition { $first.PlayerId -gt 0 } -Expected 'the first spawn'

Invoke-ClientCommand -Client $second -Command "connect $gameAddress"
Wait-ClientCondition -Clients @($first, $second) -Condition {
    $second.PlayerId -gt 0 -and $first.PlayerId -ne $second.PlayerId -and
        $first.Observed.Contains($second.PlayerId) -and $second.Observed.Contains($first.PlayerId)
} -Expected 'both spawns and mutual player visibility'

if ($env:FXSERVER_PLAYERS_TOKEN) {
    $players = Invoke-RestMethod -Uri "http://$gameAddress/players.json" -Headers @{ 'X-Players-Token' = $env:FXSERVER_PLAYERS_TOKEN } -MaximumRedirection 0 -TimeoutSec 5
    $ids = @($players | ForEach-Object { $_.id })
    if ($first.PlayerId -notin $ids -or $second.PlayerId -notin $ids) {
        throw 'The authenticated roster did not confirm both observed players were still connected.'
    }
} else {
    $status = Invoke-RestMethod -Uri "http://$gameAddress/dynamic.json" -MaximumRedirection 0 -TimeoutSec 5
    if ($status.clients -lt 2) {
        throw 'The server status did not confirm two connected players.'
    }
}

if ($ExpectedSlotMode) {
    if ($null -eq $first.SlotId -or $null -eq $second.SlotId) {
        throw 'Both clients need a recorded connectOK slot to verify the slot mode.'
    }
    if ($ExpectedSlotMode -eq 'Big' -and ($first.SlotId -ne 128 -or $second.SlotId -ne 128)) {
        throw "Big mode expected virtual slot 128 on both clients. Got $($first.SlotId) and $($second.SlotId)."
    }
    if ($ExpectedSlotMode -eq 'Fixed' -and ($first.SlotId -eq $second.SlotId -or
        $first.SlotId -gt 128 -or $second.SlotId -gt 128)) {
        throw "Fixed-slot mode expected distinct slots at or below 128. Got $($first.SlotId) and $($second.SlotId)."
    }
}

$result = [ordered]@{
    Server = $gameAddress.ToString()
    PrimaryPlayerId = $first.PlayerId
    SecondaryPlayerId = $second.PlayerId
    PrimarySlotId = $first.SlotId
    SecondarySlotId = $second.SlotId
    MutualVisibility = $true
}

if ($VerifyEntities) {
    $both = @($first, $second)
    Invoke-ClientCommand $first 'rust_onesync_population'
    Invoke-ClientCommand $second 'rust_onesync_population'
    Wait-ClientCondition -Clients $both -Expected 'local and replicated population' -Condition {
        (Read-ProbeMeasurement $first 'population' '^local=[1-9][0-9]* remote=[0-9]+$') -and
            (Read-ProbeMeasurement $second 'population' '^local=[0-9]+ remote=[1-9][0-9]*$')
    }
    Invoke-ClientCommand $second 'rust_onesync_car_observe start'
    Invoke-ClientCommand $first 'rust_onesync_car_create'
    Wait-ClientCondition -Clients $both -Expected 'vehicle creation and remote driver' -Condition {
        (Read-ProbeMeasurement $first 'vehicle-create' '^[1-9][0-9]*$') -and
            (Read-ProbeMeasurement $second 'vehicle-observe-start' '^[1-9][0-9]*$')
    }
    Invoke-ClientCommand $second 'rust_onesync_car_observe end'
    Invoke-ClientCommand $first 'rust_onesync_car_move'
    Wait-ClientCondition -Clients $both -Expected 'remote vehicle position update' -Condition {
        (Read-ProbeMeasurement $first 'vehicle-move' '^[1-9][0-9]*$') -and
            (Read-ProbeMeasurement $second 'vehicle-observe-end' '^[1-9][0-9]*$')
    }
    $vehicle = $first.Measurements['vehicle-create']
    if ($vehicle -ne $second.Measurements['vehicle-observe-start'] -or
        $vehicle -ne $first.Measurements['vehicle-move'] -or
        $vehicle -ne $second.Measurements['vehicle-observe-end']) {
        throw 'The vehicle observations did not share the created network ID.'
    }

    Invoke-ClientCommand $second 'rust_onesync_ladder_position 279.7 -1004.2 29.5 0'
    Invoke-ClientCommand $first 'rust_onesync_ladder_position 281.56 -1005.10 29.5 159'
    Wait-ClientCondition -Clients $both -Expected 'both clients at the ladder' -Condition {
        (Read-ProbeMeasurement $first 'ladder-position' '^-?[0-9.]+ -?[0-9.]+ -?[0-9.]+$') -and
            (Read-ProbeMeasurement $second 'ladder-position' '^-?[0-9.]+ -?[0-9.]+ -?[0-9.]+$')
    }
    Invoke-ClientCommand $second 'rust_onesync_ladder_observe'
    Invoke-ClientCommand $first 'rust_onesync_ladder_climb'
    Wait-ClientCondition -Clients $both -Expected 'local and remote ladder ascent' -Condition {
        (Read-ProbeMeasurement $first 'ladder-local' '^z=[0-9.]+$') -and
            (Read-ProbeMeasurement $second 'ladder-remote' '^z=[0-9.]+$')
    }

    $result.PrimaryPopulation = $first.Measurements['population']
    $result.SecondaryPopulation = $second.Measurements['population']
    $result.VehicleNetworkId = [int]$vehicle
    $result.PrimaryLadder = $first.Measurements['ladder-local']
    $result.SecondaryLadder = $second.Measurements['ladder-remote']
}

if ($VerifyDriving) {
    $both = @($first, $second)
    Invoke-ClientCommand $second 'rust_onesync_car_observe start'
    Invoke-ClientCommand $first 'rust_onesync_car_create'
    Wait-ClientCondition -Clients $both -Expected 'vehicle and first driver' -Condition {
        (Read-ProbeMeasurement $first 'vehicle-create' '^[1-9][0-9]*$') -and
            (Read-ProbeMeasurement $second 'vehicle-observe-start' '^[1-9][0-9]*$')
    }

    Invoke-ClientCommand $second 'rust_onesync_car_observe end'
    $movement = [Diagnostics.Stopwatch]::new()
    Invoke-ClientCommand $first 'rust_onesync_car_move' -Measure $movement
    Wait-ClientCondition -Clients $both -Expected 'the vehicle update from the first driver' -Condition {
        (Read-ProbeMeasurement $first 'vehicle-move' '^[1-9][0-9]*$') -and
            (Read-ProbeMeasurement $second 'vehicle-observe-end' '^[1-9][0-9]*$')
    }
    $result.VehicleMoveObservedMs = $movement.ElapsedMilliseconds

    Invoke-ClientCommand $first 'rust_onesync_control_release'
    Wait-ClientCondition -Clients $both -Expected 'the first driver exiting' -Condition {
        Read-ProbeMeasurement $first 'control-release' '^[1-9][0-9]*$'
    }
    Invoke-ClientCommand $first 'rust_onesync_control_observe'
    Invoke-ClientCommand $second 'rust_onesync_control_take'
    Wait-ClientCondition -Clients $both -Expected 'the second driver taking and moving the car' -Condition {
        (Read-ProbeMeasurement $second 'control-take' '^[1-9][0-9]*$') -and
            (Read-ProbeMeasurement $first 'control-observe' '^[1-9][0-9]*$')
    }
    $vehicle = $first.Measurements['vehicle-create']
    if ($vehicle -ne $second.Measurements['vehicle-observe-start'] -or
        $vehicle -ne $first.Measurements['vehicle-move'] -or
        $vehicle -ne $second.Measurements['vehicle-observe-end'] -or
        $vehicle -ne $first.Measurements['control-release'] -or
        $vehicle -ne $second.Measurements['control-take'] -or
        $vehicle -ne $first.Measurements['control-observe']) {
        throw 'The two drivers did not use the same network vehicle.'
    }

    Invoke-ClientCommand $second 'rust_onesync_weapon_target'
    Wait-ClientCondition -Clients $both -Expected 'a target owned by the second client' -Condition {
        Read-ProbeMeasurement $second 'weapon-target' '^[1-9][0-9]*$'
    }
    Invoke-ClientCommand $first 'rust_onesync_weapon_fire'
    Wait-ClientCondition -Clients $both -Expected 'a vehicle weapon hit on the remote target' -Condition {
        (Read-ProbeMeasurement $first 'weapon-fire' '^[1-9][0-9]*$') -and
            (Read-ProbeMeasurement $second 'weapon-hit' '^-?[0-9.]+ -> -?[0-9.]+$')
    }
    if ($first.Measurements['weapon-fire'] -ne $second.Measurements['weapon-target']) {
        throw 'The shot and damage were recorded for different vehicles.'
    }
    $result.VehicleNetworkId = [int]$vehicle
    $result.TakeoverDriver = $second.PlayerId
    $result.WeaponTargetId = [int]$second.Measurements['weapon-target']
    $result.WeaponEngineHealth = $second.Measurements['weapon-hit']
}

if ($VerifyPistol) {
    $both = @($first, $second)
    Invoke-ClientCommand $second 'rust_pistol_range observer'
    Invoke-ClientCommand $first 'rust_pistol_range shooter'
    Wait-ClientCondition -Clients $both -Expected 'both clients at the pistol range' -Condition {
        (Read-ProbeMeasurement $first 'pistol-range' '^ready$') -and
            (Read-ProbeMeasurement $second 'pistol-range' '^ready$')
    }

    Invoke-ClientCommand $second 'rust_pistol_observe'
    Invoke-ClientCommand $first 'rust_pistol_fire'
    $xyz = '^-?[0-9]+\.[0-9]+ -?[0-9]+\.[0-9]+ -?[0-9]+\.[0-9]+$'
    Wait-ClientCondition -Clients $both -Expected 'the pistol impact and its remote effect' -Condition {
        (Read-ProbeMeasurement $first 'pistol-local' $xyz) -and
            (Read-ProbeMeasurement $second 'pistol-remote-rendered' $xyz)
    }
    $localPoint = $first.Measurements['pistol-local']
    $remotePoint = $second.Measurements['pistol-remote-rendered']
    $local = $localPoint.Split(' ') | ForEach-Object { [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) }
    $remote = $remotePoint.Split(' ') | ForEach-Object { [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) }
    $distance = [Math]::Sqrt([Math]::Pow($local[0] - $remote[0], 2) +
        [Math]::Pow($local[1] - $remote[1], 2) + [Math]::Pow($local[2] - $remote[2], 2))
    if ($distance -ne 0) {
        throw "The pistol impacts differed by $distance m. Shooter: $localPoint, observer: $remotePoint."
    }
    $result.PistolLocal = $localPoint
    $result.PistolRemote = $remotePoint
    $result.PistolImpactDeltaMeters = $distance
}

if ($VerifyPistolDamage) {
    $both = @($first, $second)
    $damage = [ordered]@{}
    foreach ($mode in @('stationary', 'moving', 'covered')) {
        $ready = "pistol-damage-ready-$mode"
        $armed = "pistol-damage-armed-$mode"
        $shot = "pistol-damage-shot-$mode"
        $outcome = "pistol-damage-result-$mode"
        Invoke-ClientCommand $first "rust_pistol_damage_setup $mode shooter"
        Invoke-ClientCommand $second "rust_pistol_damage_setup $mode target"
        Wait-ClientCondition -Clients $both -Expected "$mode pistol scenario setup" -Condition {
            (Read-ProbeMeasurement $first $ready '^ready$') -and (Read-ProbeMeasurement $second $ready '^ready$')
        }
        Invoke-ClientCommand $second "rust_pistol_damage_arm $mode"
        Wait-ClientCondition -Clients $both -Expected "$mode pistol target observation" -Condition {
            Read-ProbeMeasurement $second $armed '^ready$'
        }
        Invoke-ClientCommand $first "rust_pistol_damage_shoot $mode"
        Wait-ClientCondition -Clients $both -Expected "$mode pistol shot and native damage results" -Condition {
            (Read-ProbeMeasurement $first $shot '^[1-9][0-9]* 1 (unavailable|-?[0-9]+\.[0-9]+ -?[0-9]+\.[0-9]+ -?[0-9]+\.[0-9]+)$') -and
                (Read-ProbeMeasurement $second $outcome '^[1-9][0-9]*( [0-9]+){6}$')
        }
        $shotId, $spent, $impact = $first.Measurements[$shot] -split ' ', 3
        $targetId, $before, $after, $drops, $events, $matching, $bone = $second.Measurements[$outcome].Split(' ') |
            ForEach-Object { [int]$_ }
        if ([int]$shotId -ne $targetId -or $before -le 0) {
            throw "$mode reported an invalid target or starting health. $($second.Measurements[$outcome])"
        }
        if ($mode -eq 'covered') {
            if ($before -ne $after -or $drops -ne 0 -or $events -ne 0 -or $impact -eq 'unavailable') {
                throw "The covered shot did not hit the cover cleanly. $($first.Measurements[$shot]) / $($second.Measurements[$outcome])"
            }
        } elseif ($after -ge $before -or $drops -ne 1 -or $events -ne 1 -or $matching -ne 1 -or $bone -eq 0) {
            throw "The $mode shot did not produce exactly one matching native hit. $($second.Measurements[$outcome])"
        }
        $damage[$mode] = [pscustomobject]@{
            TargetId = $targetId
            RoundsSpent = [int]$spent
            ShooterImpact = $impact
            HealthBefore = $before
            HealthAfter = $after
            HealthDrops = $drops
            DamageEvents = $events
            MatchingShooterEvents = $matching
            LastDamageBone = $bone
        }
    }
    $result.PistolDamage = [pscustomobject]$damage
}

if ($VerifyClothing) {
    $both = @($first, $second)
    $variation = '^[1-9][0-9]* -?[0-9]+ [0-9]+ [0-9]+ [0-9]+$'
    Invoke-ClientCommand $first 'rust_clothing_apply'
    Wait-ClientCondition -Clients $both -Expected 'a local outfit change' -Condition {
        Read-ProbeMeasurement $first 'clothing-local' $variation
    }
    $outfit = $first.Measurements['clothing-local']
    if ([int]($outfit.Split(' ')[0]) -ne $first.PlayerId) {
        throw 'The clothing change was recorded for the wrong server player ID.'
    }
    Invoke-ClientCommand $second "rust_clothing_observe $outfit"
    Wait-ClientCondition -Clients $both -Expected 'the replicated outfit on the remote player' -Condition {
        Read-ProbeMeasurement $second 'clothing-remote' ('^' + [regex]::Escape($outfit) + '$')
    }
    $result.ClothingVariation = $outfit
}

if ($VerifyLuaGameplay) {
    $both = @($first, $second)
    Wait-ClientCondition -Clients $both -Expected 'Lua round trips, bucket isolation and replicated bags' -Condition {
        (Read-ProbeMeasurement $first 'lua-target' ('^' + $first.PlayerId + '$')) -and
            (Read-ProbeMeasurement $second 'lua-target' ('^' + $second.PlayerId + '$')) -and
            (Read-ProbeMeasurement $first 'lua-broadcast' ('^' + $first.PlayerId + '$')) -and
            (Read-ProbeMeasurement $second 'lua-broadcast' ('^' + $second.PlayerId + '$')) -and
            (($first.Measurements['lua-isolated'] -eq [string]$first.PlayerId) -xor
                ($second.Measurements['lua-isolated'] -eq [string]$second.PlayerId)) -and
            (Read-ProbeMeasurement $first 'lua-observed-bags' ('^' + $first.PlayerId + '\|[1-9][0-9]*$')) -and
            (Read-ProbeMeasurement $second 'lua-observed-bags' ('^' + $second.PlayerId + '\|[1-9][0-9]*$'))
    }
    $firstVehicle = [int]($first.Measurements['lua-observed-bags'].Split('|')[1])
    $secondVehicle = [int]($second.Measurements['lua-observed-bags'].Split('|')[1])
    if ($firstVehicle -ne $secondVehicle) {
        throw 'Lua gameplay clients observed different vehicle network IDs.'
    }
    $result.LuaGameplayVehicleId = $firstVehicle
    $result.IsolatedPlayerId = [int]($first.Measurements['lua-isolated'] ?? $second.Measurements['lua-isolated'])
}

[pscustomobject]$result
