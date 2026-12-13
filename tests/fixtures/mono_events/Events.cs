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
        EventHandlers["managed:args"] += new Action<string, int, bool>(Receive);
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
