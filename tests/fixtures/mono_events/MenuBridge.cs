using CitizenFX.Core;
using CitizenFX.Core.Native;

public sealed class MenuBridge : BaseScript
{
    public MenuBridge()
    {
        TriggerEvent("vMenu.Enhanced:NetBridge:Hello", "02");
    }

    [EventHandler("vMenu.Enhanced:NetBridge:HelloBack")]
    public void Reply(string key)
    {
        if (API.GetInvokingResource() == "vMenu.Enhanced" && key.Length == 512)
            Debug.WriteLine("MENU-HANDSHAKE-OK");
    }
}
