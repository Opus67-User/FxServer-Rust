using System;
using System.Text;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Diagnostics;

namespace CitizenFX.Core
{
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
            foreach (var handler in handlers.ToArray()) handler.DynamicInvoke(args);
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
        protected internal EventHandlerDictionary EventHandlers { get; private set; }

        protected BaseScript() { EventHandlers = new EventHandlerDictionary(); }

        public static void TriggerEvent(string name, params object[] args)
        {
            if (events.Count >= 256) throw new InvalidOperationException("Managed event queue full");
            events.Enqueue(Tuple.Create(name, (object[])args.Clone()));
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
            return events.Count > 0 || timers.Count > 0 || scripts.Exists(script => script.handlers.Count > 0);
        }

        public static void RunTick(List<BaseScript> scripts)
        {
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
    public static class API
    {
        private static string resource;
        public static void Initialize(string name)
        {
            if (resource != null) throw new InvalidOperationException("Managed resource already initialized");
            resource = name;
        }
        public static string GetCurrentResourceName() { return resource; }
        public static string GetGameName() { return "fxserver"; }
    }
}
