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
            var send = (CallbackDelegate)response["send"];
            string path = (string)request["path"];
            if (path == "/cancel")
            {
                var onCancel = (CallbackDelegate)request["setCancelHandler"];
                onCancel(new System.Action(() => {
                    send("late reply");
                    Debug.WriteLine("MENU-CANCEL-OK");
                }));
                Debug.WriteLine("MENU-CANCEL-WAIT");
                return;
            }
            if ((string)request["method"] == "POST")
            {
                var onData = (CallbackDelegate)request["setDataHandler"];
                if (path == "/binary")
                    onData(new System.Action<byte[]>(data => send(System.BitConverter.ToString(data) == "61-00-62" ? "true" : "false")), "binary");
                else
                    onData(new System.Action<string>(data => send(data == "a\0b" ? "true" : "false")));
                return;
            }
            if ((string)request["method"] != "GET" || (string)request["path"] != "/world?test=1"
                || (string)headers["x-probe"] != "fixture")
                throw new System.InvalidOperationException("Bad managed HTTP request");
            var head = (CallbackDelegate)response["writeHead"];
            head(200, new Dictionary<string, object> {{"Content-Type", "application/json"}});
            send("{\"world\":true}");
            foreach (var player in Players)
                TriggerClientEvent(player, "managed:world", 42, true, "ready\0now");
        }));
        TriggerEvent("vMenu.Enhanced:NetBridge:Hello", "02");
    }

    [EventHandler("playerJoining")]
    public void Joining([FromSource] Player source, string previous)
    {
        Debug.WriteLine("MANAGED-JOIN " + source.Handle);
    }

    [EventHandler("managed:echo")]
    public async System.Threading.Tasks.Task Echo([FromSource] Player source, string supplied, Dictionary<string, object> payload)
    {
        if (API.GetInvokingResource() != null || supplied != "net:65535") return;
        int thread = System.Environment.CurrentManagedThreadId;
        await System.Threading.Tasks.Task.Delay(5);
        await Delay(0);
        if (thread != System.Environment.CurrentManagedThreadId || API.GetPlayerName(source.Handle) == null)
            throw new System.InvalidOperationException("Lost script scheduler");
        var state = GlobalState;
        if (API.GetResourceMetadata(API.GetCurrentResourceName(), "managed_sync", 0) == "yes")
        {
            state = source.State;
            API.SetRoutingBucketPopulationEnabled(7, false);
            API.SetPlayerRoutingBucket(source.Handle, 7);
            if (API.GetPlayerRoutingBucket(source.Handle) != 7) throw new System.InvalidOperationException("No bucket update");
            API.SetPlayerRoutingBucket(source.Handle, 0);
            API.SetRoutingBucketPopulationEnabled(7, true);
        }
        state.Set("menu:echo", payload, false);
        var saved = (Dictionary<string, object>)state.Get("menu:echo");
        state.Set("menu:echo", null, false);
        if (state.Get("menu:echo") != null) throw new System.InvalidOperationException("Stale state");
        TriggerClientEvent(source, "managed:echo:reply", source.Handle, saved);
    }

    [EventHandler("managed:fail")]
    public async System.Threading.Tasks.Task Fail([FromSource] Player source)
    {
        await Delay(0);
        throw new System.InvalidOperationException("test network exception");
    }

    [EventHandler("managed:acl")]
    public void Permissions([FromSource] Player source)
    {
        string id = source.Handle;
        int identifiers = API.GetNumPlayerIdentifiers(id);
        bool playerInfo = API.GetPlayerPing(id) >= 0 && API.GetPlayerEndpoint(id) != null
            && API.GetPlayerIdentifier(id, identifiers) == null
            && (identifiers == 0 || API.GetPlayerIdentifier(id, 0) != null)
            && API.GetPlayerPed(id) == 0 && API.GetPlayerRoutingBucket(id) == 0;
        TriggerClientEvent(source, "managed:permission", API.IsPlayerAceAllowed(id, "menu.probe"),
            API.IsPrincipalAceAllowed("group.menu", "menu.probe"), playerInfo);
    }

    [EventHandler("managed:source")]
    public void Source([FromSource] string source)
    {
        TriggerClientEvent("managed:echo:source", source);
    }

    [EventHandler("managed:echo")]
    public void LocalOnly()
    {
        Debug.WriteLine("MANAGED-LOCAL-LEAK");
    }

    [EventHandler("vMenu.Enhanced:NetBridge:HelloBack")]
    public void Reply([FromSource] string source, string key)
    {
        if (source != "internal") { Debug.WriteLine("MANAGED-BRIDGE-LEAK"); return; }
        string owner = API.GetCurrentResourceName();
        if (API.GetNumResourceMetadata(owner, "server_script") != 3
            || API.GetResourceMetadata(owner, "server_script", 0) != "server/net_bridge.js"
            || API.GetResourceMetadata(owner, "server_script", 3) != null)
            throw new System.InvalidOperationException("Bad managed resource metadata");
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
