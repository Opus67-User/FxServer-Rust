param([Parameter(Mandatory)][string]$Artifact)

$ErrorActionPreference = 'Stop'
$core = Join-Path $Artifact 'citizen/clr2/lib/mono/4.5/CitizenFX.Core.dll'
if ((Get-FileHash $core -Algorithm SHA256).Hash -ne '869581a02dc81a30af6b422e604b274804e1f9f6cd24678dddbd3fcc2925c28c') {
    throw 'Expected the Windows 38781 classic runtime.'
}
$stock = [Reflection.Assembly]::LoadFrom((Resolve-Path $core).Path)
Add-Type -Path (Join-Path $PSScriptRoot 'Core.cs')
$port = [CitizenFX.Core.Native.IConvars].Assembly
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Reflection;
using System.Threading.Tasks;

public sealed class CallbackComparison
{
    private readonly TaskCompletionSource<bool> gate = new TaskCompletionSource<bool>();
    private readonly List<string> steps = new List<string>();

    private async Task First(string value)
    {
        steps.Add("A" + value);
        await gate.Task;
        steps.Add("B" + value);
    }

    private void Second(string value) { steps.Add("C" + value); }

    public string Run(Assembly assembly, bool stock, bool delayed)
    {
        var type = assembly.GetType("CitizenFX.Core.EventHandlerEntry", true);
        var entry = Activator.CreateInstance(type, stock ? new object[] { "probe" } : new object[0]);
        var add = type.GetMethod("op_Addition");
        add.Invoke(null, new object[] { entry, new Func<string, Task>(First) });
        add.Invoke(null, new object[] { entry, new Action<string>(Second) });
        if (!delayed) gate.SetResult(true);
        var invoke = type.GetMethod("Invoke", BindingFlags.NonPublic | BindingFlags.Instance);
        var args = new object[] { "1" };
        var task = invoke.Invoke(entry, stock ? new object[] { "", args } : new object[] { args, null }) as Task;
        var initial = String.Join("", steps);
        if (delayed) gate.SetResult(true);
        if (stock) task.GetAwaiter().GetResult();
        else
        {
            var tick = assembly.GetType("CitizenFX.Core.BaseScript", true).GetMethod("RunTick");
            var scripts = Activator.CreateInstance(tick.GetParameters()[0].ParameterType);
            tick.Invoke(null, new object[] { scripts });
        }
        return initial + "|" + String.Join("", steps);
    }
}
'@
$matched = 0
foreach ($delayed in @($false, $true)) {
    $expected = [CallbackComparison]::new().Run($stock, $true, $delayed)
    $actual = [CallbackComparison]::new().Run($port, $false, $delayed)
    Write-Output "delayed=$delayed stock=$expected port=$actual"
    if ($expected -eq $actual) { $matched++ }
}
if ($matched -ne 2) { throw "Matched $matched/2 callback sequences." }
