using System;
using System.Text;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Diagnostics;
using System.IO;
using System.Linq.Expressions;
using System.Reflection;

namespace CitizenFX.Core
{
    public delegate object CallbackDelegate(params object[] args);

    public sealed class StateBag
    {
        private readonly string name;
        internal StateBag(string name) { this.name = name; }
        public object Get(string key) { return Native.API.GetStateBagValue(name, key); }
        public object this[string key] { get { return Get(key); } set { Set(key, value, true); } }
        public void Set(string key, object value, bool replicated)
        {
            Native.API.WriteState(name, key, value, replicated);
        }
    }

    public sealed class Player
    {
        internal Player(string handle) { Handle = handle; }
        public static bool operator ==(Player left, Player right) { return Object.Equals(left, right); }
        public static bool operator !=(Player left, Player right) { return !Object.Equals(left, right); }
        public override bool Equals(object other)
        {
            var player = other as Player;
            return !Object.ReferenceEquals(player, null) && Handle == player.Handle;
        }
        public override int GetHashCode() { return Handle.GetHashCode(); }
        public string Handle { get; private set; }
        public string Name { get { return Native.API.GetPlayerName(Handle); } }
        public StateBag State { get { return new StateBag("player:" + Handle); } }
    }

    public sealed class PlayerList : IEnumerable<Player>
    {
        public Player this[string id] { get { return Native.API.DoesPlayerExist(id) ? new Player(id) : null; } }
        public Player this[int id] { get { return this[id.ToString(System.Globalization.CultureInfo.InvariantCulture)]; } }
        public IEnumerator<Player> GetEnumerator()
        {
            var players = new List<Player>();
            int count = Native.API.GetNumPlayerIndices();
            for (int i = 0; i < count; i++)
            {
                string id = Native.API.GetPlayerFromIndex(i);
                if (id != null) players.Add(new Player(id));
            }
            return players.GetEnumerator();
        }
        System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() { return GetEnumerator(); }
    }

    public sealed class ExportDictionary
    {
        private static readonly Dictionary<string, Delegate> functions = new Dictionary<string, Delegate>();

        public void Add(string name, Delegate callback)
        {
            if (callback == null) throw new ArgumentNullException("callback");
            functions[name] = callback;
        }

        public dynamic this[string resource]
        {
            get
            {
                if (resource != Native.API.GetCurrentResourceName())
                    throw new NotSupportedException("Cross-resource managed exports are unavailable");
                return new LocalExports();
            }
        }

        private sealed class LocalExports : System.Dynamic.DynamicObject
        {
            public override bool TryInvokeMember(System.Dynamic.InvokeMemberBinder binder, object[] args, out object result)
            {
                Delegate function;
                if (!functions.TryGetValue(binder.Name, out function))
                    throw new MissingMethodException(binder.Name);
                result = function.DynamicInvoke(args);
                return true;
            }
        }
    }

    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public sealed class EventHandlerAttribute : Attribute
    {
        public readonly string Name;
        public EventHandlerAttribute(string name) { Name = name; }
    }

    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public sealed class TickAttribute : Attribute {}

    public sealed class EventHandlerEntry
    {
        private readonly List<Delegate> handlers = new List<Delegate>();

        public static EventHandlerEntry operator +(EventHandlerEntry entry, Delegate handler)
        {
            entry.handlers.Add(handler);
            return entry;
        }

        public static EventHandlerEntry operator -(EventHandlerEntry entry, Delegate handler)
        {
            int index = entry.handlers.LastIndexOf(handler);
            if (index >= 0) entry.handlers.RemoveAt(index);
            return entry;
        }

        internal void Invoke(object[] args)
        {
            foreach (var handler in handlers.ToArray())
            {
                var task = handler.DynamicInvoke(args) as Task;
                if (task != null) BaseScript.TrackEvent(task);
            }
        }
    }

    public sealed class EventHandlerDictionary
    {
        private readonly Dictionary<string, EventHandlerEntry> entries = new Dictionary<string, EventHandlerEntry>();
        public EventHandlerEntry this[string name]
        {
            get
            {
                EventHandlerEntry entry;
                if (!entries.TryGetValue(name, out entry)) entries[name] = entry = new EventHandlerEntry();
                return entry;
            }
            set { entries[name] = value; }
        }

        public void Add(string name, Delegate callback) { this[name] += callback; }
        internal void Deliver(string name, object[] args)
        {
            EventHandlerEntry entry;
            if (entries.TryGetValue(name, out entry)) entry.Invoke(args);
        }
    }

    public abstract class BaseScript
    {
        private static readonly Queue<Tuple<string, object[]>> events = new Queue<Tuple<string, object[]>>();
        private static readonly List<string> outbound = new List<string>();
        private static int outboundLength;
        protected internal EventHandlerDictionary EventHandlers { get; private set; }
        protected ExportDictionary Exports { get; private set; }
        protected StateBag GlobalState { get; private set; }
        protected PlayerList Players { get; private set; }

        protected BaseScript()
        {
            EventHandlers = new EventHandlerDictionary();
            Exports = new ExportDictionary();
            GlobalState = new StateBag("global");
            Players = new PlayerList();
        }

        public void RegisterHandlers()
        {
            foreach (var method in GetType().GetMethods(BindingFlags.Instance | BindingFlags.Public))
            {
                if (method.IsDefined(typeof(TickAttribute), true))
                    Tick += (Func<Task>)Delegate.CreateDelegate(typeof(Func<Task>), this, method);
                foreach (EventHandlerAttribute attribute in method.GetCustomAttributes(typeof(EventHandlerAttribute), true))
                {
                    var signature = new List<Type>();
                    foreach (var parameter in method.GetParameters()) signature.Add(parameter.ParameterType);
                    signature.Add(method.ReturnType);
                    var type = Expression.GetDelegateType(signature.ToArray());
                    EventHandlers.Add(attribute.Name, Delegate.CreateDelegate(type, this, method));
                }
            }
        }

        private static readonly List<Task> pendingEvents = new List<Task>();

        internal static void TrackEvent(Task task)
        {
            if (task.IsCompleted)
            {
                if (task.IsFaulted) throw task.Exception;
                return;
            }
            if (pendingEvents.Count >= 256) throw new InvalidOperationException("Too many pending managed events");
            pendingEvents.Add(task);
        }

        public static void TriggerClientEvent(string name, params object[] args)
        {
            SendClient("-1", name, null, args);
        }
        public static void TriggerClientEvent(Player player, string name, params object[] args)
        {
            SendClient(player.Handle, name, null, args);
        }
        public static void TriggerLatentClientEvent(string name, int bytesPerSecond, params object[] args)
        {
            SendClient("-1", name, bytesPerSecond, args);
        }
        public static void TriggerLatentClientEvent(Player player, string name, int bytesPerSecond, params object[] args)
        {
            SendClient(player.Handle, name, bytesPerSecond, args);
        }
        private static void SendClient(string target, string name, int? speed, object[] args)
        {
            var frame = EncodeEvent(name, args);
            if (frame == null) throw new ArgumentException("Unsupported managed client event");
            Native.API.Queue("client", target + ":" + (speed.HasValue ? speed.Value.ToString(System.Globalization.CultureInfo.InvariantCulture) : "") + ":" + frame);
        }

        public static void TriggerEvent(string name, params object[] args)
        {
            if (events.Count >= 256) throw new InvalidOperationException("Managed event queue full");
            string frame = EncodeEvent(name, args);
            if (frame != null && outboundLength + frame.Length <= 32768)
            {
                outbound.Add(frame);
                outboundLength += frame.Length;
            }
            events.Enqueue(Tuple.Create(name, (object[])args.Clone()));
        }

        private static string EncodeEvent(string name, object[] args)
        {
            if (String.IsNullOrEmpty(name) || name.Length > 1024 || args.Length > 64) return null;
            using (var buffer = new MemoryStream())
            using (var writer = new BinaryWriter(buffer))
            {
                writer.Write(name);
                writer.Write((byte)args.Length);
                foreach (object value in args)
                {
                    if (value == null) writer.Write((byte)0);
                    else if (value is string && ((string)value).Length <= 8192) { writer.Write((byte)1); writer.Write((string)value); }
                    else if (value is int) { writer.Write((byte)2); writer.Write((int)value); }
                    else if (value is bool) { writer.Write((byte)3); writer.Write((bool)value); }
                    else if (value is double) { writer.Write((byte)4); writer.Write((double)value); }
                    else if (value is float) { writer.Write((byte)5); writer.Write((float)value); }
                    else if (value is long) { writer.Write((byte)6); writer.Write((long)value); }
                    else return null;
                    if (buffer.Length > 24576) return null;
                }
                return Convert.ToBase64String(buffer.ToArray());
            }
        }

        public static string DrainEvents()
        {
            string frames = String.Join(",", outbound.ToArray());
            outbound.Clear();
            outboundLength = 0;
            return frames;
        }

        public static void DeliverEvent(List<BaseScript> scripts, string sender, string frame)
        {
            using (var reader = new BinaryReader(new MemoryStream(Convert.FromBase64String(frame))))
            {
                string name = reader.ReadString();
                var args = new object[reader.ReadByte()];
                for (int i = 0; i < args.Length; i++)
                {
                    switch (reader.ReadByte())
                    {
                        case 0: break;
                        case 1: args[i] = reader.ReadString(); break;
                        case 2: args[i] = reader.ReadInt32(); break;
                        case 3: args[i] = reader.ReadBoolean(); break;
                        case 4: args[i] = reader.ReadDouble(); break;
                        case 5: args[i] = reader.ReadSingle(); break;
                        case 6: args[i] = reader.ReadInt64(); break;
                        default: throw new InvalidDataException("Invalid managed event argument");
                    }
                }
                string previous = Native.API.Invoking;
                Native.API.Invoking = sender;
                try
                {
                    foreach (var script in scripts) script.EventHandlers.Deliver(name, args);
                }
                finally { Native.API.Invoking = previous; }
            }
        }

        private sealed class Handler
        {
            public Func<Task> Invoke;
            public Task Pending;
        }

        private readonly List<Handler> handlers = new List<Handler>();
        private static readonly List<Tuple<long, TaskCompletionSource<bool>>> timers =
            new List<Tuple<long, TaskCompletionSource<bool>>>();
        private static readonly Stopwatch clock = Stopwatch.StartNew();

        protected event Func<Task> Tick
        {
            add { handlers.Add(new Handler { Invoke = value }); }
            remove
            {
                int index = handlers.FindLastIndex(item => item.Invoke == value);
                if (index >= 0) handlers.RemoveAt(index);
            }
        }

        public static Task Delay(int milliseconds)
        {
            var result = new TaskCompletionSource<bool>();
            timers.Add(Tuple.Create(clock.ElapsedMilliseconds + Math.Max(0, milliseconds), result));
            return result.Task;
        }

        public static bool NeedsTick(List<BaseScript> scripts)
        {
            return Native.API.HasListeners || events.Count > 0 || timers.Count > 0 || pendingEvents.Count > 0
                || scripts.Exists(script => script.handlers.Count > 0);
        }

        public static void RunTick(List<BaseScript> scripts)
        {
            Native.API.NotifyChanges();
            for (int i = pendingEvents.Count - 1; i >= 0; i--)
            {
                var task = pendingEvents[i];
                if (!task.IsCompleted) continue;
                pendingEvents.RemoveAt(i);
                if (task.IsFaulted) throw task.Exception;
            }
            for (int n = events.Count; n > 0; n--)
            {
                var item = events.Dequeue();
                foreach (var script in scripts) script.EventHandlers.Deliver(item.Item1, item.Item2);
            }
            long now = clock.ElapsedMilliseconds;
            var scheduled = timers.ToArray();
            foreach (var script in scripts)
            {
                foreach (var handler in script.handlers.ToArray())
                {
                    if (handler.Pending != null)
                    {
                        if (!handler.Pending.IsCompleted) continue;
                        if (handler.Pending.IsFaulted) throw handler.Pending.Exception;
                    }
                    handler.Pending = handler.Invoke();
                }
            }
            foreach (var timer in scheduled)
            {
                if (timer.Item1 > now) continue;
                timers.Remove(timer);
                timer.Item2.SetResult(true);
            }
        }
    }

    public static class Debug
    {
        private static readonly StringBuilder Log = new StringBuilder();

        public static void WriteLine(string message)
        {
            if (Log.Length + (long)(message ?? "").Length >= 16384)
                throw new InvalidOperationException("Managed startup output exceeded its limit");
            Log.Append(message).Append('\n');
        }

        public static string Drain()
        {
            string result = Log.ToString();
            Log.Clear();
            return result;
        }
    }
}

namespace CitizenFX.Core.Native
{
    public interface IConvars
    {
        byte[] Read(string kind, string name);
    }

    public sealed class InputArgument
    {
        internal readonly Delegate Handler;
        private InputArgument(Delegate handler) { Handler = handler; }
        public static implicit operator InputArgument(Delegate handler) { return new InputArgument(handler); }
    }

    public static class API
    {
        private static readonly Dictionary<string, Delegate> commands = new Dictionary<string, Delegate>(StringComparer.OrdinalIgnoreCase);
        public static void RegisterCommand(string name, InputArgument handler, bool restricted)
        {
            if (handler == null || handler.Handler == null) throw new ArgumentNullException("handler");
            if (String.IsNullOrEmpty(name) || name.IndexOf('\0') >= 0 || Encoding.UTF8.GetByteCount(name) > 256)
                throw new ArgumentException("Invalid command name");
            convars.Read("command", (restricted ? "1" : "0") + name);
            commands[name] = handler.Handler;
        }
        public static void ExecuteCommand(string command) { Queue("execute", command); }
        internal static void Queue(string kind, string data)
        {
            if (data.Length > 16384) throw new InvalidOperationException("Managed request too large");
            convars.Read(kind, data);
        }
        private static Delegate http;
        public static void SetHttpHandler(InputArgument handler)
        {
            http = handler == null ? null : handler.Handler;
            Queue("http", http == null ? "0" : "1");
        }
        private static string Encode(string text)
        {
            return Convert.ToBase64String(Encoding.UTF8.GetBytes(text ?? ""));
        }
        public static void DeliverHttp(string frame)
        {
            string[] fields = frame.Substring(1).Split(':');
            var headers = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
            for (int i = 4; i < fields.Length; i += 2)
                headers[Decode(fields[i])] = Decode(fields[i + 1]);
            var request = new Dictionary<string, object> {
                {"method", Decode(fields[1])}, {"path", Decode(fields[2])},
                {"address", Decode(fields[3])}, {"headers", headers}
            };
            var head = new StringBuilder("200");
            bool sent = false;
            var response = new Dictionary<string, object>();
            response["writeHead"] = new CallbackDelegate(args => {
                if (sent) throw new InvalidOperationException("Response closed");
                head.Clear().Append(Convert.ToInt32(args[0]).ToString(System.Globalization.CultureInfo.InvariantCulture));
                if (args.Length > 1 && args[1] != null)
                    foreach (System.Collections.DictionaryEntry entry in (System.Collections.IDictionary)args[1])
                        head.Append(':').Append(Encode((string)entry.Key)).Append(':').Append(Encode((string)entry.Value));
                return null;
            });
            response["send"] = new CallbackDelegate(args => {
                if (sent) throw new InvalidOperationException("Response closed");
                Queue("respond", fields[0] + ":" + Encode(args.Length == 0 ? "" : (string)args[0]) + ":" + head);
                sent = true;
                return null;
            });
            if (http == null) Queue("respond", fields[0] + "::404");
            else http.DynamicInvoke(request, response);
        }

        private static string Decode(string encoded) { return Encoding.UTF8.GetString(Convert.FromBase64String(encoded)); }
        public static void DeliverCommand(string frame)
        {
            var fields = frame.Split(':');
            var args = new List<object>();
            for (int i = 4; i < fields.Length; i++) args.Add(Decode(fields[i]));
            commands[Decode(fields[1])].DynamicInvoke(Int32.Parse(fields[2], System.Globalization.CultureInfo.InvariantCulture), args, Decode(fields[3]));
        }

        private static readonly Dictionary<int, Delegate> listeners = new Dictionary<int, Delegate>();
        internal static bool HasListeners { get { return listeners.Count != 0; } }
        public static int AddConvarChangeListener(string pattern, InputArgument handler)
        {
            if (handler == null || handler.Handler == null) throw new ArgumentNullException("handler");
            byte[] data = convars.Read("watch", (pattern ?? "*").Split('\0')[0]);
            if (data == null) throw new ArgumentException("Invalid convar pattern");
            int cookie = BitConverter.ToInt32(data, 0);
            listeners.Add(cookie, handler.Handler);
            return cookie;
        }
        public static void RemoveConvarChangeListener(int cookie)
        {
            if (listeners.Remove(cookie))
                convars.Read("unwatch", cookie.ToString(System.Globalization.CultureInfo.InvariantCulture));
        }
        internal static void NotifyChanges()
        {
            if (!HasListeners) return;
            using (var buffer = new MemoryStream(convars.Read("changes", "")))
            using (var reader = new BinaryReader(buffer))
            {
                while (buffer.Position < buffer.Length)
                {
                    int cookie = reader.ReadInt32();
                    string name = Encoding.UTF8.GetString(reader.ReadBytes(reader.ReadInt32()));
                    Delegate callback;
                    if (listeners.TryGetValue(cookie, out callback))
                        callback.DynamicInvoke(name, "");
                }
            }
        }
        private static string resource;
        [ThreadStatic] internal static string Invoking;
        public static string GetInvokingResource() { return Invoking; }
        public static int GetHashKey(string value)
        {
            unchecked
            {
                uint hash = 0;
                foreach (byte input in Encoding.UTF8.GetBytes(value ?? ""))
                {
                    if (input == 0) break;
                    int lower = input >= 65 && input <= 90 ? input + 32 : input;
                    hash = (hash + (uint)(sbyte)lower) * 1025;
                    hash ^= hash >> 6;
                }
                hash *= 9;
                hash ^= hash >> 11;
                return (int)(hash * 32769);
            }
        }
        private static IConvars convars;
        public static void Initialize(string name, IConvars reader)
        {
            if (resource != null) throw new InvalidOperationException("Managed resource already initialized");
            resource = name;
            convars = reader;
        }
        public static string GetConvar(string name, string fallback)
        {
            byte[] data = convars.Read("s", name);
            return data == null ? (fallback == null ? null : fallback.Split('\0')[0]) : Encoding.UTF8.GetString(data);
        }
        public static int GetConvarInt(string name, int fallback)
        {
            byte[] data = convars.Read("i", name);
            return data == null ? fallback : BitConverter.ToInt32(data, 0);
        }
        public static bool GetConvarBool(string name, bool fallback)
        {
            return GetConvarInt(name, fallback ? 1 : 0) != 0;
        }
        public static float GetConvarFloat(string name, float fallback)
        {
            byte[] data = convars.Read("f", name);
            return data == null ? fallback : BitConverter.ToSingle(data, 0);
        }
        public static void SetConvarReplicated(string name, string value)
        {
            if (name == null || value == null) throw new ArgumentNullException();
            var data = name.Split('\0')[0] + "\0" + value.Split('\0')[0];
            if (data.Length > 16384) throw new ArgumentException("Managed convar too large");
            convars.Read("replicate", data);
        }
        public static long GetGameTimer() { return BitConverter.ToInt64(convars.Read("timer", ""), 0); }
        public static void ProfilerEnterScope(string name)
        {
            if (name != null) convars.Read("enter", name.Split('\0')[0]);
        }
        public static void ProfilerExitScope() { convars.Read("exit", ""); }
        public static bool ProfilerIsRecording() { return convars.Read("recording", "") != null; }
        public static string GetCurrentResourceName() { return resource; }
        public static int StartFindKvp(string prefix)
        {
            return BitConverter.ToInt32(convars.Read("kvp_start", prefix ?? ""), 0);
        }
        public static string FindKvp(int handle)
        {
            byte[] data = convars.Read("kvp_next", handle.ToString(System.Globalization.CultureInfo.InvariantCulture));
            return data == null ? null : Encoding.UTF8.GetString(data);
        }
        public static void EndFindKvp(int handle)
        {
            convars.Read("kvp_end", handle.ToString(System.Globalization.CultureInfo.InvariantCulture));
        }
        public static string GetResourceKvpString(string key)
        {
            byte[] data = convars.Read("kvp_get", key);
            return data == null ? null : Encoding.UTF8.GetString(data);
        }
        public static void SetResourceKvp(string key, string value)
        {
            if (key == null || value == null) throw new ArgumentNullException();
            Queue("kvp_set", key.Split('\0')[0] + "\0" + value);
        }
        public static void DeleteResourceKvp(string key) { Queue("kvp_delete", key); }
        public static bool SaveResourceFile(string owner, string path, string data, int length)
        {
            if (owner != resource || path == null || path.IndexOf('\0') >= 0 || data == null) return false;
            string request = length.ToString(System.Globalization.CultureInfo.InvariantCulture) + "\0" + path + "\0" + data;
            return convars.Read("save", request) != null;
        }
        public static string LoadResourceFile(string owner, string path)
        {
            if (owner != resource || path == null) return null;
            byte[] data = convars.Read("file", path);
            return data == null ? null : Encoding.UTF8.GetString(data);
        }
        public static bool IsDuplicityVersion() { return true; }
        public static int GetGameBuildNumber() { return 0; }
        public static string GetPlayerName(string handle)
        {
            byte[] data = convars.Read("player", handle);
            return data == null ? null : Encoding.UTF8.GetString(data);
        }
        public static bool DoesPlayerExist(string handle) { return GetPlayerName(handle) != null; }
        public static int GetNumPlayerIndices() { return BitConverter.ToInt32(convars.Read("count", ""), 0); }
        public static string GetPlayerFromIndex(int index)
        {
            byte[] data = convars.Read("index", index.ToString(System.Globalization.CultureInfo.InvariantCulture));
            return data == null ? null : Encoding.UTF8.GetString(data);
        }
        internal static void WriteState(string bag, string key, object value, bool replicated)
        {
            if (String.IsNullOrEmpty(key) || key.IndexOf('\0') >= 0) throw new ArgumentException("Invalid state key");
            string payload;
            if (value == null) payload = "n";
            else if (value is string) payload = "s" + (string)value;
            else if (value is bool) payload = (bool)value ? "t" : "f";
            else if (value is int || value is long) payload = "i" + Convert.ToString(value, System.Globalization.CultureInfo.InvariantCulture);
            else if (value is double) payload = "d" + ((double)value).ToString("R", System.Globalization.CultureInfo.InvariantCulture);
            else if (value is float) payload = "r" + ((float)value).ToString("R", System.Globalization.CultureInfo.InvariantCulture);
            else throw new NotSupportedException("Unsupported managed state value");
            if (convars.Read(replicated ? "publish" : "store", bag + "\0" + key + "\0" + payload) == null)
                throw new InvalidOperationException("State bag write rejected");
        }
        public static dynamic GetStateBagValue(string bag, string key)
        {
            byte[] data = convars.Read("bag", bag + "\0" + key);
            if (data == null) return null;
            switch (data[0])
            {
                case 1: return Encoding.UTF8.GetString(data, 1, data.Length - 1);
                case 2: return BitConverter.ToInt32(data, 1);
                case 3: return BitConverter.ToBoolean(data, 1);
                case 4: return BitConverter.ToDouble(data, 1);
                case 5: return BitConverter.ToSingle(data, 1);
                case 6: return BitConverter.ToInt64(data, 1);
                default: throw new NotSupportedException("Unsupported managed state value");
            }
        }
        public static bool StateBagHasKey(string bag, string key)
        {
            return convars.Read("has", bag + "\0" + key) != null;
        }
        public static string GetGameName() { return "fxserver"; }
    }
}
