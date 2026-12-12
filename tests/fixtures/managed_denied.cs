using CitizenFX.Core;

public sealed class Denied : BaseScript
{
    public Denied()
    {
        System.IO.File.ReadAllBytes("denied.txt");
    }
}
