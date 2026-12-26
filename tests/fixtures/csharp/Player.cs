using CitizenFX.Core;
using CitizenFX.Core.Native;
using System;
using System.Dynamic;
using System.Collections.Generic;
using System.Linq;

public sealed class PlayerProbe : BaseScript
{
    private bool started;

    [EventHandler("playerConnecting")]
    private async void Connecting([FromSource] Player player, string name, CallbackDelegate reject, dynamic deferrals)
    {
        Check("connecting", name.Length > 0, player.Name == name, int.Parse(player.Handle) >= 65536, player.Identifiers.Any());
        deferrals.defer();
        await Delay(50);
        deferrals.update("C# check");
        await Delay(200);
        deferrals.done();
        Check("deferred");
    }

    [EventHandler("playerJoining")]
    private void Joining([FromSource] Player player, string old)
    {
        Check("joining", player.Handle, int.Parse(old) >= 65536);
    }

    [EventHandler("playerDropped")]
    private void Dropped([FromSource] Player player, string reason)
    {
        Check("dropped", player.Handle, reason);
        Check("done");
    }

    [EventHandler("csharp:begin")]
    private async void Begin([FromSource] Player player, string text, int number, float real, ExpandoObject map, Vector3 vector)
    {
        if (started) return;
        started = true;
        Check("begin", player.Handle, text, number, real, ((IDictionary<string, object>)map)["a"], vector.X, vector.Z);
        Check("players", Players.Count(), Players[int.Parse(player.Handle)].Name == player.Name, player.Character != null, player.Character.Position.Length() > 1);
        player.State.Set("probe", 5, true);
        Check("state", (object)player.State.Get("probe"));
        var bucket = API.GetPlayerRoutingBucket(player.Handle);
        API.SetPlayerRoutingBucket(player.Handle, 3);
        Check("bucket", bucket, API.GetPlayerRoutingBucket(player.Handle));
        API.SetPlayerRoutingBucket(player.Handle, 0);
        var handle = API.CreateVehicleServerSetter((uint)API.GetHashKey("adder"), "automobile", 200f, -930f, 31f, 90f);
        var end = API.GetGameTimer() + 3000;
        while (!API.DoesEntityExist(handle) && API.GetGameTimer() < end) await Delay(50);
        var vehicle = Entity.FromHandle(handle);
        Check("vehicle", vehicle is Vehicle, (int)vehicle.Model == API.GetHashKey("adder"), Math.Round(vehicle.Heading), Math.Round(vehicle.Position.X));
        API.DeleteEntity(handle);
        player.TriggerEvent("csharp:hello", "x", 2, new { b = true }, null, new byte[] { 1, 2, 255 });
    }

    [EventHandler("csharp:unregistered")]
    private void Unregistered(int value)
    {
        Check("plain", value);
    }

    [EventHandler("csharp:answer")]
    private async void Answer([FromSource] Player player, int count, string text, int number, ExpandoObject map, object none, object bytes)
    {
        Check("answer", count, text, number, ((IDictionary<string, object>)map)["b"], none == null, bytes is byte[] ? ((byte[])bytes).Length : -1);
        Check("before", (int)Exports["csharp_b"].Double(4));
        API.ExecuteCommand("restart csharp_b");
        await Delay(1500);
        Check("restarted", API.GetResourceState("csharp_b"), (int)Exports["csharp_b"].Double(5));
        API.ExecuteCommand("stop csharp_b");
        await Delay(500);
        try { Check("stopped", (int)Exports["csharp_b"].Double(6)); }
        catch (Exception error) { Check("stopped", error.GetType().Name); }
        player.Drop("finished");
    }

    private static void Check(string name, params object[] values)
    {
        Debug.WriteLine("PLAYER|" + name + "|" + string.Join("|", values.Select(value => Convert.ToString(value, System.Globalization.CultureInfo.InvariantCulture))));
    }
}
