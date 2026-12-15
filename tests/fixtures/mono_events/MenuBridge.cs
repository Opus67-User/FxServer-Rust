using CitizenFX.Core;
using System.Collections.Generic;
using CitizenFX.Core.Native;

public sealed class MenuBridge : BaseScript
{
    public MenuBridge()
    {
        API.RegisterCommand("menu_check", new System.Action<int, List<object>, string>((source, args, raw) =>
        {
            if (source == 0 && raw == "menu_check ready")
                Debug.WriteLine("MENU-HANDSHAKE-OK");
        }), false);
        API.SetHttpHandler(new System.Action<object, object>((req, res) =>
        {
            var request = (IDictionary<string, object>)req;
            var response = (IDictionary<string, object>)res;
            var headers = (IDictionary<string, object>)request["headers"];
            if ((string)request["method"] != "GET" || (string)request["path"] != "/world?test=1"
                || (string)headers["x-probe"] != "fixture")
                throw new System.InvalidOperationException("Bad managed HTTP request");
            var head = (CallbackDelegate)response["writeHead"];
            var send = (CallbackDelegate)response["send"];
            head(200, new Dictionary<string, object> {{"Content-Type", "application/json"}});
            send("{\"world\":true}");
            foreach (var player in Players)
                TriggerClientEvent(player, "managed:world", 42, true, "ready\0now");
        }));
        TriggerEvent("vMenu.Enhanced:NetBridge:Hello", "02");
    }

    [EventHandler("vMenu.Enhanced:NetBridge:HelloBack")]
    public void Reply(string key)
    {
        if (!API.SaveResourceFile(API.GetCurrentResourceName(), "probe.txt", "a\0b!", 3)
            || API.LoadResourceFile(API.GetCurrentResourceName(), "probe.txt") != "a\0b"
            || API.SaveResourceFile("other", "probe.txt", "x", 1)
            || API.SaveResourceFile(API.GetCurrentResourceName(), "../probe.txt", "x", 1))
            throw new System.InvalidOperationException("Bad managed resource file");
        API.SetResourceKvp("menu-test", "test-data");
        int scan = API.StartFindKvp("menu-");
        if (API.FindKvp(scan) != "menu-test" || API.GetResourceKvpString("menu-test") != "test-data")
            throw new System.InvalidOperationException("Bad managed KVP");
        API.EndFindKvp(scan);
        API.DeleteResourceKvp("menu-test");
        if (API.GetResourceKvpString("menu-test") != null)
            throw new System.InvalidOperationException("Stale managed KVP");
        if (API.GetInvokingResource() == "vMenu.Enhanced" && key.Length == 512)
            API.ExecuteCommand("menu_check ready");
    }
}
