using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Security;
using System.Security.Permissions;
using System.Text;
using CitizenFX.Core;
using CitizenFX.Core.Native;

public sealed class Convars : MarshalByRefObject, IConvars
{
    private readonly BinaryReader input;
    private readonly int thread = Environment.CurrentManagedThreadId;

    public Convars(BinaryReader reader) { input = reader; }
    public override object InitializeLifetimeService() { return null; }
    public byte[] Read(string kind, string name)
    {
        if (Environment.CurrentManagedThreadId != thread)
            throw new InvalidOperationException("Convar lookup outside managed script tick");
        if (name == null || name.Length > 16384) return null;
        string prefix = kind == "s" || kind == "i" || kind == "f" ? "CONVAR " : "QUERY ";
        Console.WriteLine(prefix + kind + " " + Convert.ToBase64String(Encoding.UTF8.GetBytes(name)));
        int size = input.ReadInt32();
        if (size == -1) return null;
        if (size < 0 || size > 1024 * 1024) throw new InvalidDataException("Invalid convar length");
        var data = input.ReadBytes(size);
        if (data.Length != size) throw new EndOfStreamException();
        return data;
    }
}

public sealed class Runner : MarshalByRefObject
{
    private readonly List<BaseScript> scripts = new List<BaseScript>();

    public string Start(byte[] image, string name, IConvars convars)
    {
        if (AppDomain.CurrentDomain.IsFullyTrusted)
            throw new SecurityException("Expected restricted resource domain");
        API.Initialize(name, convars);
        var assembly = Assembly.Load(image);
        bool classic = false;
        foreach (var reference in assembly.GetReferencedAssemblies())
        {
            if (reference.Name == "CitizenFX.Core.Server" && reference.Version == new Version(0, 0, 0, 0))
                classic = true;
        }
        if (!classic)
            throw new InvalidDataException("Expected a classic server assembly");
        foreach (var type in assembly.GetExportedTypes())
        {
            if (type.IsSubclassOf(typeof(BaseScript)) && !type.IsAbstract && !type.ContainsGenericParameters)
            {
                var script = (BaseScript)Activator.CreateInstance(type);
                script.RegisterHandlers();
                scripts.Add(script);
            }
        }
        if (scripts.Count == 0)
            throw new InvalidDataException("No public classic BaseScript found");
        return Reply();
    }

    public string Tick(string frames)
    {
        try { return RunTick(frames); }
        catch (Exception error)
        {
            var failure = error.GetBaseException();
            if (!(failure is VerificationException)) throw;
            var site = failure.TargetSite;
            if (site == null || site.DeclaringType == null) throw;
            string name = site.DeclaringType.FullName + "." + site.Name;
            if (name.Length > 256) throw;
            foreach (char c in name)
                if (!Char.IsLetterOrDigit(c) && "._+<>".IndexOf(c) < 0) throw;
            return "ERROR VerificationException in " + name;
        }
    }

    private string RunTick(string frames)
    {
        if (frames.Length != 0)
        {
            foreach (string frame in frames.Split(','))
            {
                if (frame.StartsWith("!", StringComparison.Ordinal))
                {
                    API.DeliverHttp(frame);
                    continue;
                }
                if (frame.StartsWith(":", StringComparison.Ordinal))
                {
                    API.DeliverCommand(frame);
                    continue;
                }
                int split = frame.IndexOf(':');
                if (frame.StartsWith("@", StringComparison.Ordinal))
                {
                    BaseScript.DeliverEvent(scripts, null, frame.Substring(split + 1), frame.Substring(1, split - 1));
                    continue;
                }
                string sender = Encoding.UTF8.GetString(Convert.FromBase64String(frame.Substring(0, split)));
                BaseScript.DeliverEvent(scripts, sender, frame.Substring(split + 1));
            }
        }
        BaseScript.RunTick(scripts);
        return Reply();
    }

    private string Reply()
    {
        string prefix = BaseScript.NeedsTick(scripts) ? "TICK " : "OK ";
        string events = BaseScript.DrainEvents();
        return prefix + Convert.ToBase64String(Encoding.UTF8.GetBytes(Debug.Drain()))
            + (events.Length == 0 ? "" : " " + events);
    }
}

internal static class Host
{
    private static int Main(string[] args)
    {
        try
        {
            var input = new BinaryReader(Console.OpenStandardInput());
            int length = input.ReadInt32();
            if (length <= 0 || length > 1024 * 1024)
                throw new InvalidDataException("Invalid image length");
            var image = input.ReadBytes(length);
            if (image.Length != length)
                throw new EndOfStreamException();
            var setup = new AppDomainSetup { ApplicationBase = AppDomain.CurrentDomain.BaseDirectory };
            if (args.Length == 2)
            {
                setup.ApplicationBase = args[1];
                setup.PrivateBinPath = "lib";
            }
            var grants = new PermissionSet(PermissionState.None);
            grants.AddPermission(new SecurityPermission(SecurityPermissionFlag.Execution));
            grants.AddPermission(new ReflectionPermission(ReflectionPermissionFlag.RestrictedMemberAccess));
            if (args.Length == 2)
            {
                var discovery = new FileIOPermission(PermissionState.None);
                discovery.AddPathList(FileIOPermissionAccess.PathDiscovery,
                    Path.Combine(setup.ApplicationBase, Path.GetFileName(typeof(Host).Assembly.Location)));
                discovery.AddPathList(FileIOPermissionAccess.PathDiscovery,
                    Path.Combine(setup.ApplicationBase, "CitizenFX.Core.Server.dll"));
                foreach (string file in Directory.GetFiles(Path.Combine(setup.ApplicationBase, "lib"), "*.dll"))
                    discovery.AddPathList(FileIOPermissionAccess.PathDiscovery, file);
                grants.AddPermission(discovery);
            }
            var domain = AppDomain.CreateDomain("Resource", null, setup, grants);
            var runner = (Runner)domain.CreateInstanceAndUnwrap(typeof(Runner).Assembly.FullName, typeof(Runner).FullName);
            var convars = new Convars(input);
            Console.WriteLine(runner.Start(image, args.Length > 0 ? args[0] : "", convars));
            for (;;)
            {
                int operation = input.BaseStream.ReadByte();
                if (operation == -1) break;
                string frames = "";
                if (operation == 2)
                {
                    int size = input.ReadInt32();
                    if (size <= 0 || size > 65536) throw new InvalidDataException("Invalid managed event batch");
                    byte[] data = input.ReadBytes(size);
                    if (data.Length != size) throw new EndOfStreamException();
                    frames = Encoding.ASCII.GetString(data);
                }
                else if (operation != 1) throw new InvalidDataException("Invalid managed operation");
                string reply = runner.Tick(frames);
                Console.WriteLine(reply);
                if (reply.StartsWith("ERROR ", StringComparison.Ordinal)) return 1;
            }
            GC.KeepAlive(runner);
            GC.KeepAlive(convars);
            return 0;
        }
        catch (Exception error)
        {
            Console.WriteLine("ERROR " + error.GetBaseException().GetType().Name);
            return 1;
        }
    }
}
