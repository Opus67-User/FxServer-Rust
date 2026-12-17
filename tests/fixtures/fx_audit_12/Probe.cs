using CitizenFX.Core;
using System.Collections.Generic;
using System.Threading.Tasks;

public sealed class Probe : BaseScript
{
    [EventHandler("audit12")]
    public static void Receive(string value)
    {
        Debug.WriteLine("event " + value);
    }

    [EventHandler("audit12")]
    private void Hidden(string value)
    {
        Debug.WriteLine("private " + value);
    }

    [EventHandler("audit12")]
    private static void HiddenStatic(string value)
    {
        Debug.WriteLine("static12 " + value);
    }

    [Tick]
    private Task Once()
    {
        Tick -= Once;
        Debug.WriteLine("tick12");
        return Task.FromResult(0);
    }

    [Command("open12")]
    public void Open(int source, List<object> args, string raw)
    {
        Debug.WriteLine("open " + source + " " + raw);
        TriggerEvent("audit12", args[0]);
    }

    [Command("lock12", Restricted = true)]
    private static void Locked(string[] args)
    {
        Debug.WriteLine("locked " + args[0]);
    }
}
