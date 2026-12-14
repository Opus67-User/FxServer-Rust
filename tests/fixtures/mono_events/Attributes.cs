using CitizenFX.Core;
using CitizenFX.Core.Native;
using System.Threading.Tasks;

public sealed class Attributes : BaseScript
{
    [Tick]
    public async Task Start()
    {
        Tick -= Start;
        await Delay(0);
        TriggerEvent("probe:first", 1);
        TriggerEvent("probe:second", 2);
    }

    [EventHandler("probe:first")]
    [EventHandler("probe:second")]
    public async Task Receive(int index)
    {
        await Delay(0);
        Debug.WriteLine(API.GetCurrentResourceName() + "|" + index);
    }
}
