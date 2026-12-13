using System;
using System.Text;
using System.Collections.Generic;
using System.Threading.Tasks;
using System.Diagnostics;

namespace CitizenFX.Core
{
    public abstract class BaseScript
    {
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
            return timers.Count > 0 || scripts.Exists(script => script.handlers.Count > 0);
        }

        public static void RunTick(List<BaseScript> scripts)
        {
            long now = clock.ElapsedMilliseconds;
            foreach (var timer in timers.ToArray())
            {
                if (timer.Item1 > now) continue;
                timers.Remove(timer);
                timer.Item2.SetResult(true);
            }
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
