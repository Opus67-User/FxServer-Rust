using CitizenFX.Core;
using System;
using System.Threading.Tasks;

public sealed class TickProbe : BaseScript
{
    private bool waiting;
    private int count;

    public TickProbe()
    {
        Tick += Run;
        Debug.WriteLine("MANAGED|start");
    }

    private async Task Run()
    {
        if (waiting) throw new InvalidOperationException("overlapping tick");
        waiting = true;
        await Delay(50);
        waiting = false;
        if (++count == 1) Debug.WriteLine("MANAGED|first");
        if (count == 2)
        {
            Tick -= Run;
            Debug.WriteLine("MANAGED|removed");
        }
        if (count > 2) throw new InvalidOperationException("tick was not removed");
    }
}
