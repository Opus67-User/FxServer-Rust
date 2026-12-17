using CitizenFX.Core;
using CitizenFX.Core.Native;
using System;
using System.Threading.Tasks;

public sealed class Order : BaseScript
{
    private readonly int main = Environment.CurrentManagedThreadId;

    public Order()
    {
        EventHandlers["delay"] += new Func<string, Task>(Wait);
        EventHandlers["delay"] += new Action<string>(After);
        EventHandlers["control"] += new Action(() => Debug.WriteLine("control"));
        EventHandlers["failure"] += new Func<string, Task>(Fail);
        EventHandlers["failure"] += new Action(() => Debug.WriteLine("local-only"));
        EventHandlers["failure"] += new Action<string>(Recovered);
    }

    private async Task Wait(string value)
    {
        Debug.WriteLine("A " + value);
        await Delay(0);
        Debug.WriteLine("B " + value);
    }

    private void After(string value)
    {
        if (Environment.CurrentManagedThreadId != main) throw new InvalidOperationException();
        Debug.WriteLine("C " + value + " " + API.GetInvokingResource());
    }

    private async Task Fail([FromSource] string source)
    {
        Debug.WriteLine("start " + source);
        await Delay(0);
        throw new InvalidOperationException("private exception text");
    }

    private void Recovered([FromSource] string source)
    {
        Debug.WriteLine("end " + source);
    }
}
