using System; using System.Threading.Tasks; using CitizenFX.Core; using CitizenFX.Core.Native;
public class Peer : BaseScript {
  public Peer() {
    Exports.Add("ask", new Func<int, CallbackDelegate, object>((v, cb) => cb(v)));
    Exports.Add("give", new Func<object>(() => new Func<int, int>(x => x + 100)));
    EventHandlers["cb:event"] += new Action<CallbackDelegate>(cb => Debug.WriteLine("CB|cs|event|" + cb(4)));
    Tick += Once;
  }
  async Task Once() { Tick -= Once; await Delay(250);
    Debug.WriteLine("CB|cs|twice|" + Exports["trusted"].twice(new Func<int, int>(x => x + 10)));
    Debug.WriteLine("CB|cs|keep|" + Exports["trusted"].keep(new Func<int, string>(x => "got " + x))); }
}
