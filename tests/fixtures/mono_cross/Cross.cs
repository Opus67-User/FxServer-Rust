using CitizenFX.Core;
using CitizenFX.Core.Native;
using System;
using System.Threading.Tasks;

public sealed class Cross : BaseScript
{
    public Cross()
    {
        if (API.GetCurrentResourceName() == "managed_receiver")
            EventHandlers["managed:request"] += new Action<string, int, bool>(Receive);
        else
        {
            EventHandlers["managed:response"] += new Action<int>(Reply);
            Send();
        }
    }

    private async void Send()
    {
        await Delay(200);
        Debug.WriteLine("CHECK|hash|" + API.GetHashKey("adder"));
        TriggerEvent("managed:request", "sample", 21, true);
    }

    private void Receive(string name, int number, bool flag)
    {
        Debug.WriteLine("CHECK|received|" + API.GetInvokingResource() + "|" + name + "|" + number + "|" + flag);
        TriggerEvent("managed:response", number * 2);
    }

    private void Reply(int number)
    {
        Debug.WriteLine("CHECK|reply|" + API.GetInvokingResource() + "|" + number);
        Later();
    }

    private async void Later()
    {
        var background = Task.Run(async () => {
            await Task.Delay(1500);
            return 42;
        });
        await Delay(2000);
        Debug.WriteLine("CHECK|late|" + await background);
    }
}
