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
    public class CommandAttribute : Attribute
    {
        public string Command;
        public bool Restricted;
        public CommandAttribute(string command) { Command = command; }
    }

    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public sealed class EventHandlerAttribute : Attribute
    {
        public readonly string Name;
        public EventHandlerAttribute(string name) { Name = name; }
    }

    [AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
    public sealed class TickAttribute : Attribute {}

    [AttributeUsage(AttributeTargets.Parameter)]
    public sealed class FromSourceAttribute : Attribute {}

    public sealed class EventHandlerEntry
    {
        private struct Handler
        {
            public readonly Delegate Callback;
            public readonly Type Source;
            public readonly int Count;

            public Handler(Delegate callback)
            {
                Callback = callback;
                var parameters = callback.Method.GetParameters();
                Count = parameters.Length;
                Source = null;
                if (Count > 0 && parameters[0].IsDefined(typeof(FromSourceAttribute), false))
                {
                    var type = parameters[0].ParameterType;
                    if (type == typeof(Player) || type == typeof(string)) Source = type;
                }
            }
        }

        private readonly List<Handler> handlers = new List<Handler>();

        public static EventHandlerEntry operator +(EventHandlerEntry entry, Delegate handler)
        {
            entry.handlers.Add(new Handler(handler));
            return entry;
        }

        public static EventHandlerEntry operator -(EventHandlerEntry entry, Delegate handler)
        {
            int index = entry.handlers.FindLastIndex(item => item.Callback == handler);
            if (index >= 0) entry.handlers.RemoveAt(index);
            return entry;
        }

        internal bool AcceptsSource { get { return handlers.Exists(handler => handler.Source != null); } }

        internal void Invoke(object[] args, string player)
        {
            InvokeRemaining(handlers.ToArray(), 0, args, player);
        }

        private static void InvokeRemaining(Handler[] snapshot, int index, object[] args, string player)
        {
            while (index < snapshot.Length)
            {
                var handler = snapshot[index++];
                var arguments = args;
                if (handler.Source != null)
                {
                    arguments = new object[handler.Count];
                    if (handler.Source == typeof(Player))
                    {
                        if (player == null) continue;
                        arguments[0] = new Player(player);
                    }
                    else arguments[0] = player == null ? "internal" : "net:" + player;
                    Array.Copy(args, 0, arguments, 1, Math.Min(args.Length, arguments.Length - 1));
                }
                else if (player != null) continue;
                try
                {
                    var task = handler.Callback.DynamicInvoke(arguments) as Task;
                    if (task == null) continue;
                    if (!task.IsCompleted && index < snapshot.Length)
                    {
                        Defer(task, snapshot, index, args, player);
                        return;
                    }
                    BaseScript.TrackEvent(task, player != null);
                }
                catch (Exception error)
                {
                    if (player == null) throw;
                    Debug.NetworkError(error);
                }
            }
        }

        private static void Defer(Task task, Handler[] snapshot, int index, object[] args, string player)
        {
            string sender = Native.API.Invoking;
            BaseScript.TrackEvent(task, player != null, () =>
            {
                string previous = Native.API.Invoking;
                Native.API.Invoking = sender;
                try { InvokeRemaining(snapshot, index, args, player); }
                finally { Native.API.Invoking = previous; }
            });
        }
    }

    public sealed class EventHandlerDictionary
    {
        private readonly Dictionary<string, EventHandlerEntry> entries = new Dictionary<string, EventHandlerEntry>();
        private static readonly HashSet<string> subscriptions = new HashSet<string>();
        public EventHandlerEntry this[string name]
        {
            get
            {
                EventHandlerEntry entry;
                if (!entries.TryGetValue(name, out entry)) entries[name] = entry = new EventHandlerEntry();
                return entry;
            }
            set
            {
                entries[name] = value;
                if (value.AcceptsSource && subscriptions.Add(name))
                    Native.API.Queue("subscribe", name);
            }
        }

        public void Add(string name, Delegate callback) { this[name] += callback; }
        internal void Deliver(string name, object[] args, string player = null)
        {
            EventHandlerEntry entry;
            if (entries.TryGetValue(name, out entry)) entry.Invoke(args, player);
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
            const BindingFlags flags = BindingFlags.Instance | BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
            foreach (var method in GetType().GetMethods(flags))
            {
                var target = method.IsStatic ? null : this;
                if (method.IsDefined(typeof(TickAttribute), true))
                    Tick += (Func<Task>)Delegate.CreateDelegate(typeof(Func<Task>), target, method);
                foreach (EventHandlerAttribute attribute in method.GetCustomAttributes(typeof(EventHandlerAttribute), true))
                {
                    var signature = new List<Type>();
                    foreach (var parameter in method.GetParameters()) signature.Add(parameter.ParameterType);
                    signature.Add(method.ReturnType);
                    var type = Expression.GetDelegateType(signature.ToArray());
                    EventHandlers.Add(attribute.Name, Delegate.CreateDelegate(type, target, method));
                }
                foreach (CommandAttribute command in method.GetCustomAttributes(typeof(CommandAttribute), true))
                    RegisterCommand(method, target, command);
            }
        }

        private static void RegisterCommand(MethodInfo method, object target, CommandAttribute command)
        {
            var parameters = method.GetParameters();
            Native.API.RegisterCommand(command.Command, new Action<int, List<object>, string>((source, args, raw) =>
            {
                object[] values;
                if (parameters.Length == 0) values = null;
                else if (parameters.Length == 1 && parameters[0].ParameterType == typeof(Player))
                    values = new object[] { new Player(source.ToString()) };
                else if (parameters.Length == 1)
                    values = new object[] { args.ConvertAll(x => (string)x).ToArray() };
                else if (parameters.Length == 2 && Array.Exists(parameters, p => p.ParameterType == typeof(Player)))
                    values = new object[] { new Player(source.ToString()), args.ConvertAll(x => (string)x).ToArray() };
                else values = new object[] { source, args, raw };
                method.Invoke(target, values);
            }), command.Restricted);
        }

        private sealed class PendingEvent
        {
            public Task Task;
            public bool Network;
            public Action Resume;
        }

        private static readonly List<PendingEvent> pendingEvents = new List<PendingEvent>();

        internal static void TrackEvent(Task task, bool network = false, Action resume = null)
        {
            if (task.IsCompleted && resume == null)
            {
                if (task.IsFaulted) throw task.Exception;
                return;
            }
            if (pendingEvents.Count >= 256) throw new InvalidOperationException("Too many pending managed events");
            pendingEvents.Add(new PendingEvent { Task = task, Network = network, Resume = resume });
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

        internal static bool WriteValue(BinaryWriter writer, object value, int depth)
        {
            if (depth > 16) return false;
            if (value == null) writer.Write((byte)0);
            else if (value is string && ((string)value).Length <= 8192) { writer.Write((byte)1); writer.Write((string)value); }
            else if (value is int) { writer.Write((byte)2); writer.Write((int)value); }
            else if (value is bool) { writer.Write((byte)3); writer.Write((bool)value); }
            else if (value is double) { writer.Write((byte)4); writer.Write((double)value); }
            else if (value is float) { writer.Write((byte)5); writer.Write((float)value); }
            else if (value is long) { writer.Write((byte)6); writer.Write((long)value); }
            else if (value is byte[])
            {
                var bytes = (byte[])value;
                if (bytes.Length > 24576) return false;
                writer.Write((byte)9);
                writer.Write((ushort)bytes.Length);
                writer.Write(bytes);
            }
            else if (value is System.Collections.IList)
            {
                var items = (System.Collections.IList)value;
                if (items.Count > 4096) return false;
                writer.Write((byte)7);
                writer.Write((ushort)items.Count);
                foreach (var item in items)
                    if (!WriteValue(writer, item, depth + 1)) return false;
            }
            else if (value is System.Collections.IDictionary)
            {
                var map = (System.Collections.IDictionary)value;
                if (map.Count > 4096) return false;
                writer.Write((byte)8);
                writer.Write((ushort)map.Count);
                foreach (System.Collections.DictionaryEntry entry in map)
                {
                    string key = entry.Key as string;
                    if (key == null || key.Length > 8192) return false;
                    writer.Write(key);
                    if (!WriteValue(writer, entry.Value, depth + 1)) return false;
                }
            }
            else return false;
            return writer.BaseStream.Length <= 24576;
        }

        internal static object ReadValue(BinaryReader reader, int depth)
        {
            if (depth > 16) throw new InvalidDataException("Managed event nested too deeply");
            byte tag = reader.ReadByte();
            switch (tag)
            {
                case 0: return null;
                case 1: return reader.ReadString();
                case 2: return reader.ReadInt32();
                case 3: return reader.ReadBoolean();
                case 4: return reader.ReadDouble();
                case 5: return reader.ReadSingle();
                case 6: return reader.ReadInt64();
                case 7:
                case 8:
                    int count = reader.ReadUInt16();
                    if (count > 4096) throw new InvalidDataException("Managed collection too large");
                    if (tag == 7)
                    {
                        var list = new List<object>(count);
                        for (int i = 0; i < count; i++) list.Add(ReadValue(reader, depth + 1));
                        return list;
                    }
                    var map = new Dictionary<string, object>(count);
                    for (int i = 0; i < count; i++) map[reader.ReadString()] = ReadValue(reader, depth + 1);
                    return map;
                case 9:
                    int length = reader.ReadUInt16();
                    byte[] data = reader.ReadBytes(length);
                    if (data.Length != length) throw new EndOfStreamException();
                    return data;
                default: throw new InvalidDataException("Invalid managed event argument");
            }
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
                    if (!WriteValue(writer, value, 0)) return null;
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

        public static void DeliverEvent(List<BaseScript> scripts, string sender, string frame, string player = null)
        {
            using (var reader = new BinaryReader(new MemoryStream(Convert.FromBase64String(frame))))
            {
                string name = reader.ReadString();
                var args = new object[reader.ReadByte()];
                for (int i = 0; i < args.Length; i++) args[i] = ReadValue(reader, 0);
                string previous = Native.API.Invoking;
                Native.API.Invoking = sender;
                try
                {
                    foreach (var script in scripts) script.EventHandlers.Deliver(name, args, player);
                }
                finally { Native.API.Invoking = previous; }
            }
        }

        private sealed class Handler
        {
            public Func<Task> Invoke;
            public Task Pending;
            public bool Removed;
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
                if (index < 0) return;
                var handler = handlers[index];
                handlers.RemoveAt(index);
                handler.Removed = true;
                if (handler.Pending != null && !handler.Pending.IsCompleted) TrackEvent(handler.Pending);
            }
        }

        public static Task Delay(int milliseconds)
        {
            var result = new TaskCompletionSource<bool>();
            lock (timers)
            {
                timers.Add(Tuple.Create(clock.ElapsedMilliseconds + Math.Max(0, milliseconds), result));
            }
            return result.Task;
        }

        public static bool NeedsTick(List<BaseScript> scripts)
        {
            lock (timers) if (timers.Count > 0) return true;
            return Native.API.HasListeners || events.Count > 0 || pendingEvents.Count > 0
                || scripts.Exists(script => script.handlers.Count > 0);
        }

        public static void RunTick(List<BaseScript> scripts)
        {
            Native.API.NotifyChanges();
            for (int i = pendingEvents.Count - 1; i >= 0; i--)
            {
                var pending = pendingEvents[i];
                if (!pending.Task.IsCompleted) continue;
                pendingEvents.RemoveAt(i);
                if (pending.Task.IsFaulted)
                {
                    if (!pending.Network) throw pending.Task.Exception;
                    Debug.NetworkError(pending.Task.Exception);
                }
                if (pending.Resume != null) pending.Resume();
            }
            for (int n = events.Count; n > 0; n--)
            {
                var item = events.Dequeue();
                foreach (var script in scripts) script.EventHandlers.Deliver(item.Item1, item.Item2);
            }
            long now = clock.ElapsedMilliseconds;
            List<Tuple<long, TaskCompletionSource<bool>>> scheduled = null;
            lock (timers)
            {
                if (timers.Count != 0)
                {
                    scheduled = timers.FindAll(timer => timer.Item1 <= now);
                    if (scheduled.Count != 0) timers.RemoveAll(timer => timer.Item1 <= now);
                }
            }
            foreach (var script in scripts)
            {
                foreach (var handler in script.handlers.ToArray())
                {
                    if (handler.Removed) continue;
                    if (handler.Pending != null)
                    {
                        if (!handler.Pending.IsCompleted) continue;
                        if (handler.Pending.IsFaulted) throw handler.Pending.Exception;
                    }
                    handler.Pending = handler.Invoke();
                    if (handler.Removed && handler.Pending != null) TrackEvent(handler.Pending);
                }
            }
            if (scheduled != null)
                foreach (var timer in scheduled) timer.Item2.SetResult(true);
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

        internal static void NetworkError(Exception error)
        {
            string message = "Managed network handler failed: " + error.GetBaseException().GetType().Name;
            if (Log.Length + message.Length < 16384) WriteLine(message);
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
        private sealed class HttpCallbacks
        {
            public Delegate Data;
            public Delegate Cancel;
            public bool Binary;
            public bool Cancelled;
            public readonly Stopwatch Age = Stopwatch.StartNew();
        }
        private static readonly Dictionary<string, HttpCallbacks> requests = new Dictionary<string, HttpCallbacks>();

        private static void InvokeHttpCallback(Delegate callback, params object[] args)
        {
            if (callback == null) return;
            object result = callback is CallbackDelegate
                ? ((CallbackDelegate)callback)(args)
                : callback.DynamicInvoke(args);
            if (result is Task) BaseScript.TrackEvent((Task)result);
        }

        public static void DeliverHttp(string frame)
        {
            string[] fields = frame.Substring(1).Split(':');
            HttpCallbacks callbacks;
            if (fields[0][0] == '-' || fields[0][0] == '+')
            {
                string key = fields[0].Substring(1);
                if (!requests.TryGetValue(key, out callbacks)) return;
                if (fields[0][0] == '-')
                {
                    requests.Remove(key);
                    callbacks.Cancelled = true;
                    InvokeHttpCallback(callbacks.Cancel);
                }
                else
                {
                    var data = callbacks.Data;
                    callbacks.Data = null;
                    InvokeHttpCallback(data, callbacks.Binary ? (object)Convert.FromBase64String(fields[1]) : Decode(fields[1]));
                }
                return;
            }
            if (http == null) { Queue("respond", fields[0] + "::404"); return; }
            if (requests.Count >= 64)
            {
                foreach (string key in new List<string>(requests.Keys))
                    if (requests[key].Age.ElapsedMilliseconds >= 30000) requests.Remove(key);
                if (requests.Count >= 64) { Queue("respond", fields[0] + "::503"); return; }
            }
            string id = fields[0];
            callbacks = new HttpCallbacks();
            requests.Add(id, callbacks);
            var headers = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
            for (int i = 4; i < fields.Length; i += 2)
                headers[Decode(fields[i])] = Decode(fields[i + 1]);
            var request = new Dictionary<string, object> {
                {"method", Decode(fields[1])}, {"path", Decode(fields[2])},
                {"address", Decode(fields[3])}, {"headers", headers}
            };
            request["setDataHandler"] = new CallbackDelegate(args => {
                if (callbacks.Cancelled) return null;
                if (!requests.ContainsKey(id)) throw new InvalidOperationException("Request closed");
                if (callbacks.Data == null) Queue("http_data", id);
                callbacks.Data = (Delegate)args[0];
                callbacks.Binary = args.Length > 1 && (string)args[1] == "binary";
                return null;
            });
            request["setCancelHandler"] = new CallbackDelegate(args => {
                callbacks.Cancel = (Delegate)args[0];
                return null;
            });
            var head = new StringBuilder("200");
            var response = new Dictionary<string, object>();
            response["writeHead"] = new CallbackDelegate(args => {
                if (callbacks.Cancelled) return null;
                if (!requests.ContainsKey(id)) throw new InvalidOperationException("Response closed");
                head.Clear().Append(Convert.ToInt32(args[0]).ToString(System.Globalization.CultureInfo.InvariantCulture));
                if (args.Length > 1 && args[1] != null)
                    foreach (System.Collections.DictionaryEntry entry in (System.Collections.IDictionary)args[1])
                        head.Append(':').Append(Encode((string)entry.Key)).Append(':').Append(Encode((string)entry.Value));
                return null;
            });
            response["send"] = new CallbackDelegate(args => {
                if (callbacks.Cancelled) return null;
                if (!requests.ContainsKey(id)) throw new InvalidOperationException("Response closed");
                Queue("respond", id + ":" + Encode(args.Length == 0 ? "" : (string)args[0]) + ":" + head);
                requests.Remove(id);
                return null;
            });
            InvokeHttpCallback(http, request, response);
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
        private static byte[] ScriptNative(string name, params string[] args)
        {
            for (int i = 0; i < args.Length; i++) args[i] = (args[i] ?? "").Split('\0')[0];
            string data = name + "\0" + String.Join("\0", args);
            if (data.Length > 16384) throw new ArgumentException("Managed native arguments too long");
            return convars.Read("native", data);
        }
        private static string NativeText(string name, params string[] args)
        {
            var data = ScriptNative(name, args);
            return data == null ? null : Encoding.UTF8.GetString(data);
        }
        private static int NativeNumber(string name, params string[] args)
        {
            return BitConverter.ToInt32(ScriptNative(name, args), 0);
        }
        private static string Number(int value) { return value.ToString(System.Globalization.CultureInfo.InvariantCulture); }

        public static bool IsPlayerAceAllowed(string player, string permission) { return ScriptNative("IsPlayerAceAllowed", player, permission) != null; }
        public static bool IsPrincipalAceAllowed(string principal, string permission) { return ScriptNative("IsPrincipalAceAllowed", principal, permission) != null; }
        public static int GetNumResourceMetadata(string resource, string key) { return NativeNumber("GetNumResourceMetadata", resource, key); }
        public static string GetResourceMetadata(string resource, string key, int index) { return NativeText("GetResourceMetadata", resource, key, Number(index)); }
        public static int GetPlayerPing(string player) { return NativeNumber("GetPlayerPing", player); }
        public static int GetPlayerPed(string player) { return NativeNumber("GetPlayerPed", player); }
        public static string GetPlayerEndpoint(string player) { return NativeText("GetPlayerEndpoint", player); }
        public static int GetNumPlayerIdentifiers(string player) { return NativeNumber("GetNumPlayerIdentifiers", player); }
        public static string GetPlayerIdentifier(string player, int index) { return NativeText("GetPlayerIdentifier", player, Number(index)); }
        public static int GetPlayerRoutingBucket(string player) { return NativeNumber("GetPlayerRoutingBucket", player); }
        public static void SetPlayerRoutingBucket(string player, int bucket) { ScriptNative("SetPlayerRoutingBucket", player, Number(bucket)); }
        public static void SetRoutingBucketPopulationEnabled(int bucket, bool enabled) { ScriptNative("SetRoutingBucketPopulationEnabled", Number(bucket), enabled ? "1" : "0"); }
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
            else
            {
                using (var buffer = new MemoryStream())
                using (var writer = new BinaryWriter(buffer))
                {
                    if (!BaseScript.WriteValue(writer, value, 0)) throw new NotSupportedException("Unsupported managed state value");
                    payload = "x" + Convert.ToBase64String(buffer.ToArray());
                }
            }
            if (convars.Read(replicated ? "publish" : "store", bag + "\0" + key + "\0" + payload) == null)
                throw new InvalidOperationException("State bag write rejected");
        }
        public static dynamic GetStateBagValue(string bag, string key)
        {
            byte[] data = convars.Read("bag", bag + "\0" + key);
            if (data == null) return null;
            if (data[0] == 0) throw new NotSupportedException("Unsupported managed state value");
            if (data[0] == 1) return Encoding.UTF8.GetString(data, 1, data.Length - 1);
            using (var reader = new BinaryReader(new MemoryStream(data)))
                return BaseScript.ReadValue(reader, 0);
        }
        public static bool StateBagHasKey(string bag, string key)
        {
            return convars.Read("has", bag + "\0" + key) != null;
        }
        public static string GetGameName() { return "fxserver"; }
    }
}
