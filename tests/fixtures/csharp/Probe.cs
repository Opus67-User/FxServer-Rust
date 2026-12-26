using CitizenFX.Core;
using CitizenFX.Core.Native;
using System;
using System.Collections.Generic;
using System.Dynamic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

public sealed class Probe : BaseScript
{
    private readonly bool first = API.GetCurrentResourceName() == "csharp_a";
    private int ticks;

    public Probe()
    {
        Check("construct", API.GetCurrentResourceName(), API.GetResourceState(API.GetCurrentResourceName()));
        if (!first)
        {
            Exports.Add("Double", new Func<int, int>(value => value * 2));
            EventHandlers["csharp:peer"] += new Action<string, CallbackDelegate>((text, callback) =>
                Check("peer", text, API.GetInvokingResource(), callback.Invoke("reply")));
            return;
        }
        Exports.Add("Sum", new Func<int, int, int>((left, right) => left + right));
        Exports.Add("Slow", new Func<int, Task<object>>(async value =>
        {
            await Delay(50);
            return (object)(value + 1);
        }));
        Exports.Add("Describe", new Func<IDictionary<string, object>, object>(value =>
        {
            var list = (List<object>)value["list"];
            return new { name = value["name"], count = list.Count, last = list.Last() };
        }));
        Exports.Add("Fail", new Func<int>(() => { throw new InvalidOperationException("expected"); }));
        EventHandlers["csharp:lua"] += new Action<int, float, string, bool, object, Vector3, ExpandoObject, CallbackDelegate>(
            (number, real, text, flag, none, vector, map, callback) => Check("event", number, real, text, flag,
                none == null, vector.X, vector.Y, vector.Z, ((IDictionary<string, object>)map)["a"], callback.Invoke(41)));
        EventHandlers["onResourceStart"] += new Action<string>(name => Check("start", name));
        API.RegisterCommand("csharp_command", new Action<int, List<object>, string>((source, args, raw) =>
            Check("command", source, args.Count, args[0], args[1], raw)), true);
        Tick += Count;
        Run();
    }

    private async Task Count()
    {
        ticks++;
        await Delay(10);
    }

    private static void Check(string name, params object[] values)
    {
        Debug.WriteLine("CHECK|" + API.GetCurrentResourceName() + "|" + name + "|" + string.Join("|", values.Select(Text)));
    }

    private static string Text(object value)
    {
        if (value == null) return "null";
        var list = value as System.Collections.IEnumerable;
        if (list != null && !(value is string)) return "[" + string.Join(",", list.Cast<object>().Select(Text)) + "]";
        return value.GetType().Name + ":" + Convert.ToString(value, System.Globalization.CultureInfo.InvariantCulture);
    }

    private static void Attempt(string name, Func<object> action)
    {
        try { Check(name, action()); }
        catch (Exception error) { Check(name, "error", error.GetType().Name, error.Message.Split('\n')[0].Trim()); }
    }

    private async void Run()
    {
        await Delay(500);
        Attempt("hash", () => API.GetHashKey("adder"));
        Attempt("convar", () => API.GetConvar("csharp_text", "none") + API.GetConvarInt("csharp_number", 7));
        Attempt("convar_float", () => API.GetConvarFloat("csharp_float", 1.5f));
        Attempt("convar_default", () => API.GetConvarFloat("csharp_absent", 2.25f));
        Attempt("metadata", () => API.GetResourceMetadata("csharp_a", "probe_entry", 0) + API.GetNumResourceMetadata("csharp_a", "probe_entry"));
        Attempt("metadata_missing", () => API.GetResourceMetadata("csharp_a", "absent", 0));
        Attempt("file", () => API.LoadResourceFile("csharp_a", "data.txt").Trim());
        Attempt("file_missing", () => API.LoadResourceFile("csharp_a", "absent.txt"));
        Attempt("save", () => API.SaveResourceFile("csharp_a", "saved.txt", "árvíz", -1));
        Attempt("saved", () => API.LoadResourceFile("csharp_a", "saved.txt"));
        Attempt("kvp", () => { API.SetResourceKvp("text", "value"); API.SetResourceKvpInt("number", -5); API.SetResourceKvpFloat("real", 1.25f);
            return API.GetResourceKvpString("text") + API.GetResourceKvpInt("number") + API.GetResourceKvpFloat("real").ToString("0.00", System.Globalization.CultureInfo.InvariantCulture); });
        Attempt("shape", () => { var id = API.CreateColshapeSphere(1.5f, 2.5f, 3.5f, 4.5f);
            float x = 0, y = 0, z = 0, radius = 0; var ok = API.GetColshapeSphereData(id, ref x, ref y, ref z, ref radius);
            var inside = API.IsPointInsideColshape(id, 1.5f, 2.5f, 3f); API.DeleteColshape(id);
            return new object[] { ok, x, y, z, radius, inside }; });
        Attempt("pool", () => ((IEnumerable<object>)API.GetAllVehicles()).Count());
        Attempt("player", () => API.GetPlayerName("9999"));
        Attempt("null_argument", () => API.GetPlayerPed(null));
        Attempt("num_players", () => API.GetNumPlayerIndices());
        Attempt("instance", () => API.GetInstanceId() != 0);
        Attempt("timer", () => API.GetGameTimer() > 0);
        Attempt("cancel", () => { TriggerEvent("csharp:cancel"); return API.WasEventCanceled(); });
        Attempt("not_canceled", () => { TriggerEvent("csharp:nobody"); return API.WasEventCanceled(); });
        GlobalState.Set("fromCsharp", new { a = 1, b = "two" }, false);
        Attempt("state", () => ((IDictionary<string, object>)GlobalState.Get("fromCsharp"))["b"]);
        Attempt("state_missing", () => GlobalState.Get("absent"));
        Attempt("peer_export", () => Exports["csharp_b"].Double(21));
        Attempt("peer_missing", () => Exports["csharp_b"].Nothing(1));
        Attempt("lua_export", () => Exports["lua_peer"].Add(2, 3));
        Attempt("lua_callback", () => Exports["lua_peer"].Call(new Func<string, string>(text => text + "!")));
        Attempt("lua_missing", () => Exports["lua_peer"].Nothing());
        TriggerEvent("csharp:peer", "hello", new Func<string, string>(text => text + " back"));
        TriggerEvent("csharp:ready", new List<object> { 1, 2.5, "x", null, new Vector3(1, 2, 3) }, new Func<int, string, string>((number, text) => text + number));
        Attempt("binary", () => API.GetPasswordHash("x").Length);
        if (API.GetConvarInt("csharp_threads", 0) != 0)
        {
            var name = await Task.Run(() => API.GetConvar("csharp_text", ""));
            Check("thread", name);
        }
        await Delay(1500);
        Check("ticked", ticks > 5);
        Attempt("lua_state", () => GlobalState.Get("fromLua"));
        Check("done");
    }
}
