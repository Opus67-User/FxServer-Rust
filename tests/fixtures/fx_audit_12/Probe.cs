using CitizenFX.Core;
using System.Collections.Generic;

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

    [Command("open12")]
    public void Open(int source, List<object> args, string raw)
    {
        Debug.WriteLine("open " + source + " " + raw);
        TriggerEvent("audit12", args[0]);
    }

    [Command("lock12", Restricted = true)]
    public static void Locked(string[] args)
    {
        Debug.WriteLine("locked " + args[0]);
    }
}
