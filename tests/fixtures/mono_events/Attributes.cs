using CitizenFX.Core;
using CitizenFX.Core.Native;
using System.Threading.Tasks;

public sealed class Attributes : BaseScript
{
    public Attributes()
    {
        if (API.GetConvar("VMENU_LABEL\0ignored", "") != "alpha"
            || API.GetConvar("vmenu_hidden", "fallback") != "fallback"
            || API.GetConvar("vmenu_binary", "") != "\uFFFD"
            || API.GetConvarInt("vmenu_count", 0) != 42
            || API.GetConvarInt("vmenu_label", -1) != -1
            || !API.GetConvarBool("vmenu_enabled", false)
            || API.GetConvarFloat("vmenu_scale", 0) != 2.5f)
            throw new System.InvalidOperationException("Unexpected startup convar");
    }

    [Tick]
    public async Task Start()
    {
        Tick -= Start;
        await Delay(0);
        if (API.GetConvar("vmenu_label", "") != "beta")
            throw new System.InvalidOperationException("Stale convar");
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
