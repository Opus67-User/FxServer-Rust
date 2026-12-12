using System;
using System.Text;

namespace CitizenFX.Core
{
    public abstract class BaseScript {}

    public static class Debug
    {
        private static readonly StringBuilder Log = new StringBuilder();

        public static void WriteLine(string message)
        {
            if (Log.Length + (long)(message ?? "").Length >= 16384)
                throw new InvalidOperationException("Managed startup output exceeded its limit");
            Log.Append(message).Append('\n');
        }

        public static string StartupLog() { return Log.ToString(); }
    }
}
