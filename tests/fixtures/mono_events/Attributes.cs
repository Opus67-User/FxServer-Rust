using CitizenFX.Core;
using CitizenFX.Core.Native;
using System.Threading.Tasks;

public sealed class Attributes : BaseScript
{
    public Attributes()
    {
        GlobalState.Set("weather", "test\0data", true);
        GlobalState.Set("revision", 12345678901L, false);
        if ((string)GlobalState.Get("weather") != "test\0data" || (long)GlobalState.Get("revision") != 12345678901L)
            throw new System.InvalidOperationException("Unexpected state write");
        GlobalState.Set("weather", null, true);
        if (API.StateBagHasKey("global", "weather"))
            throw new System.InvalidOperationException("Stale state");
        long started = API.GetGameTimer();
        API.ProfilerEnterScope("managed");
        API.ProfilerExitScope();
        if (API.ProfilerIsRecording() || API.GetGameTimer() < started)
            throw new System.InvalidOperationException("Unexpected profiler or timer state");
        API.SetConvarReplicated("menu_visible", "enabled");
        API.SetConvarReplicated("vmenu_hidden", "denied write");
        int cookie = 0;
        cookie = API.AddConvarChangeListener("VMENU_*", new System.Action<object, object>((name, reserved) =>
        {
            if ((string)name != "vmenu_label" || (string)reserved != "" || API.GetConvar("vmenu_label", "") != "beta")
                throw new System.InvalidOperationException("Bad listener input");
            API.RemoveConvarChangeListener(cookie);
            Debug.WriteLine("changed");
        }));
        Exports.Add("double", new System.Func<int, int>(value => value * 2));
        if ((int)Exports[API.GetCurrentResourceName()].@double(21) != 42
            || API.GetNumPlayerIndices() != 0 || Players[1] != null
            || API.GetPlayerFromIndex(0) != null
            || !API.StateBagHasKey("global", "count")
            || (int)GlobalState.Get("count") != 42
            || GlobalState.Get("missing") != null)
            throw new System.InvalidOperationException("Unexpected script context");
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
        int thread = System.Environment.CurrentManagedThreadId;
        await Task.Delay(20);
        await Delay(0);
        if (thread != System.Environment.CurrentManagedThreadId)
            throw new System.InvalidOperationException("Detached tick did not resume on the script thread");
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
