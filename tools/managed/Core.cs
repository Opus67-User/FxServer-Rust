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

        protected BaseScript() { EventHandlers = new EventHandlerDictionary(); }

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
            return events.Count > 0 || timers.Count > 0 || pendingEvents.Count > 0
                || scripts.Exists(script => script.handlers.Count > 0);
        }

        public static void RunTick(List<BaseScript> scripts)
        {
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

    public static class API
    {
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
        public static string GetCurrentResourceName() { return resource; }
        public static bool IsDuplicityVersion() { return true; }
        public static int GetGameBuildNumber() { return 0; }
        public static string GetGameName() { return "fxserver"; }
    }
}
