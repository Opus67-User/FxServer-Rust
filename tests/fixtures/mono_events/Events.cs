using CitizenFX.Core;
using CitizenFX.Core.Native;
using System;
using System.Threading.Tasks;

public sealed class Events : BaseScript
{
    private int count;
    private bool pending;
    private int received;

    public Events()
    {
        Debug.WriteLine("CHECK|resource|" + API.GetCurrentResourceName());
        Debug.WriteLine("CHECK|game|" + API.GetGameName());
        Debug.WriteLine("CHECK|library|" + ProbeLibrary.Twice(21));
        if (API.LoadResourceFile(API.GetCurrentResourceName(), "/config/sample.txt") != "sample"
            || API.LoadResourceFile("other", "config/sample.txt") != null
            || API.LoadResourceFile(API.GetCurrentResourceName(), "../server.toml") != null
            || API.LoadResourceFile(API.GetCurrentResourceName(), "absent.txt") != null)
            throw new InvalidOperationException("Unexpected resource file access");
        EventHandlers["managed:args"] += new Action<string, int, bool>(Receive);
        API.RegisterCommand("managed_sample", new Action<int, System.Collections.Generic.List<object>, string>((source, args, raw) =>
            Debug.WriteLine("CHECK|cmd|" + source + "|" + args[0] + "|" + raw)), true);
        Tick += Run;
    }

    private void Receive(string name, int value, bool flag)
    {
        Debug.WriteLine("CHECK|event|" + name + "|" + value + "|" + flag);
        received++;
    }

    private async Task Run()
    {
        if (pending) throw new InvalidOperationException("overlapping tick");
        pending = true;
        await Delay(10);
        if (++count == 1) TriggerEvent("managed:args", "sample", 42, true);
        if (count == 12)
        {
            Tick -= Run;
            Debug.WriteLine("CHECK|ticks|" + count + "|" + received);
            Debug.WriteLine("CHECK|DONE");
        }
        pending = false;
    }
}
