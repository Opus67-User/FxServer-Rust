using CitizenFX.Core;
using System;
using System.Threading.Tasks;

public sealed class Cadence : BaseScript
{
    private int completed;
    private int busy;

    public Cadence()
    {
        Debug.WriteLine("CHECK|start");
        for (int i = 0; i < 32; i++) Subscribe(i);
    }

    private void Subscribe(int index)
    {
        int n = 0;
        int bit = 1 << index;
        Func<Task> tick = null;
        tick = async delegate
        {
            if ((busy & bit) != 0) throw new InvalidOperationException("overlapping tick");
            busy |= bit;
            await Delay(10);
            busy &= ~bit;
            if (++n == 12)
            {
                Tick -= tick;
                if (++completed == 32)
                {
                    Debug.WriteLine("CHECK|completed|384");
                    Debug.WriteLine("CHECK|DONE");
                }
            }
        };
        Tick += tick;
    }
}
