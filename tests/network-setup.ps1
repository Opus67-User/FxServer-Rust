$ErrorActionPreference = 'Stop'
$DashboardPort = 40120
$source = Get-Content -Raw -Encoding UTF8 (Join-Path $PSScriptRoot '../tools/portable/network-setup.ps1')
. ([scriptblock]::Create($source.Substring(0, $source.IndexOf('$mode = Select-NetworkMode'))))

$interactiveSetup = $false
function Assert-Equal($Actual, $Expected) {
    if ($Actual -ne $Expected) { throw "Expected $Expected, received $Actual" }
}

function Test-ConsolePrompt {
    $reader = [Console]::In
    $writer = [Console]::Out
    $output = [System.IO.StringWriter]::new()
    try {
        [Console]::SetIn([System.IO.StringReader]::new("bad`n`nY`n n `n"))
        [Console]::SetOut($output)
        Assert-Equal (Show-Question 'Online?') 'Yes'
        Assert-Equal (Show-Question 'Remote?') 'No'
        Assert-Equal ($output.ToString().Contains('Online? (y/n): ')) $true
        Assert-Equal ($output.ToString().Contains('Please enter y or n.')) $true
    } finally {
        [Console]::SetIn($reader)
        [Console]::SetOut($writer)
        $output.Dispose()
    }
}
Test-ConsolePrompt

function New-TestGateway {
    $table = New-Object System.Collections.ArrayList
    [pscustomobject]@{ Address = '192.0.2.5'; Table = $table }
}

$gateway = New-TestGateway
Assert-Equal (Get-PortState $null 30120 @('TCP','UDP')) 'unknown'
Assert-Equal (Get-PortState $gateway 30120 @('TCP','UDP')) 'missing'
foreach ($protocol in @('TCP','UDP')) {
    [void]$gateway.Table.Add([pscustomobject]@{ ExternalPort = 30120; Protocol = $protocol; InternalPort = 30120; InternalClient = $gateway.Address; Enabled = $true })
}
Assert-Equal (Get-PortState $gateway 30120 @('TCP','UDP')) 'mapped'
$gateway.Table[1].InternalClient = '192.0.2.6'
Assert-Equal (Get-PortState $gateway 30120 @('TCP','UDP')) 'conflict'
$gateway.Table[1].InternalClient = $gateway.Address
$gateway.Table[0].Enabled = $false
Assert-Equal (Get-PortState $gateway 30120 @('TCP')) 'conflict'

function Write-Setup { }
function Show-Question { $script:answers.Dequeue() }
function Show-Notice { }
function Get-GatewayState { $script:gateway }
function Test-PortFirewall { return $true }
$gateway.Table[0].Enabled = $true
$script:answers = [System.Collections.Queue]::new()
Assert-Equal (Request-Port $gateway 'FiveM' 30120 @('TCP','UDP')) $true

function Test-FirewallRequest {
    function Start-Process {
        param($FilePath, $WorkingDirectory, $ArgumentList, $Verb, $WindowStyle, [switch]$Wait, [switch]$PassThru)
        Assert-Equal $Verb 'RunAs'
        Assert-Equal $WindowStyle 'Hidden'
        $encoded = ($ArgumentList -split ' ')[-1]
        $script:request = [Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($encoded))
        [void][scriptblock]::Create($script:request)
        [pscustomobject]@{ ExitCode = 0 }
    }
    Enable-PortFirewall 30120 @('TCP','UDP')
    Assert-Equal ($script:request.Contains("30120; `$protocols='TCP,UDP'")) $true
    Enable-PortFirewall 40120 @('TCP')
    Assert-Equal ($script:request.Contains("40120; `$protocols='TCP'")) $true
}
Test-FirewallRequest

function Test-ForwardingChanges {
    $table = [pscustomobject]@{ Entries = @{} }
    Add-Member -InputObject $table -MemberType ScriptMethod -Name Add -Value {
        param($External, $Protocol, $Internal, $Client, $Enabled, $Description)
        if ($External -ne 30120 -or $Internal -ne 30120 -or $Client -ne '192.0.2.5' -or !$Enabled) { throw 'Incorrect mapping' }
        $this.Entries[$Protocol] = $Description
    }
    Add-Member -InputObject $table -MemberType ScriptMethod -Name Remove -Value {
        param($Port, $Protocol)
        $this.Entries.Remove($Protocol)
    }
    $testGateway = [pscustomobject]@{ Address = '192.0.2.5'; Table = $table }
    function Get-PortState($Gateway, $Port, $Protocols) {
        foreach ($protocol in $Protocols) {
            if (!$Gateway.Table.Entries.ContainsKey($protocol)) { return 'missing' }
        }
        return 'mapped'
    }
    function Enable-PortFirewall { if ($reject) { throw 'Access denied' } }
    $reject = $false
    Enable-PortForwarding $testGateway 30120 @('TCP','UDP') 'missing'
    Assert-Equal $table.Entries.Count 2
    $table.Entries.Remove('UDP')
    $reject = $true
    Enable-PortForwarding $testGateway 30120 @('TCP','UDP') 'missing'
    Assert-Equal $table.Entries.Count 1
    Assert-Equal $table.Entries.ContainsKey('TCP') $true
}
Test-ForwardingChanges

function Enable-PortForwarding($Gateway, $Port, $Protocols, $State) {
    $script:changes += "$Port/$($Protocols -join '+')"
}
function Test-Choice($Choices, $ExpectedMode, $ExpectedChanges) {
    $script:answers = [System.Collections.Queue]::new([object[]]$Choices)
    $script:changes = @()
    Assert-Equal (Select-NetworkMode) $ExpectedMode
    Assert-Equal ($script:changes -join ',') $ExpectedChanges
    Assert-Equal $script:answers.Count 0
}

Test-Choice @('No') 10 ''
Test-Choice @('Cancel') 13 ''
$gateway.Table[0].Enabled = $false
Test-Choice @('Yes','No') 11 ''
$gateway = New-TestGateway
Test-Choice @('Yes','No','No') 11 ''
Test-Choice @('Yes','Yes','No') 11 '30120/TCP+UDP'
Test-Choice @('Yes','No','Yes','Yes') 12 '40120/TCP'
Test-Choice @('Yes','Yes','Yes','Yes') 12 '30120/TCP+UDP,40120/TCP'
$gateway = $null
Test-Choice @('Yes','No','Yes','No') 12 ''
Write-Output 'Network mode and forwarding decisions passed.'
