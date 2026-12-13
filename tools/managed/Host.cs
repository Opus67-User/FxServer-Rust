using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Security;
using System.Security.Permissions;
using System.Text;
using CitizenFX.Core;

public sealed class Runner : MarshalByRefObject
{
    private readonly List<BaseScript> scripts = new List<BaseScript>();

    public string Start(byte[] image)
    {
        if (AppDomain.CurrentDomain.IsFullyTrusted)
            throw new SecurityException("Expected restricted resource domain");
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
                scripts.Add((BaseScript)Activator.CreateInstance(type));
        }
        if (scripts.Count == 0)
            throw new InvalidDataException("No public classic BaseScript found");
        return Reply();
    }

    public string Tick()
    {
        BaseScript.RunTick(scripts);
        return Reply();
    }

    private string Reply()
    {
        string prefix = BaseScript.NeedsTick(scripts) ? "TICK " : "OK ";
        return prefix + Convert.ToBase64String(Encoding.UTF8.GetBytes(Debug.Drain()));
    }
}

internal static class Host
{
    private static int Main()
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
            var grants = new PermissionSet(PermissionState.None);
            grants.AddPermission(new SecurityPermission(SecurityPermissionFlag.Execution));
            var domain = AppDomain.CreateDomain("Resource", null, setup, grants);
            var runner = (Runner)domain.CreateInstanceAndUnwrap(typeof(Runner).Assembly.FullName, typeof(Runner).FullName);
            Console.WriteLine(runner.Start(image));
            while (input.BaseStream.ReadByte() == 1)
                Console.WriteLine(runner.Tick());
            GC.KeepAlive(runner);
            return 0;
        }
        catch (Exception error)
        {
            Console.WriteLine("ERROR " + error.GetBaseException().GetType().Name);
            return 1;
        }
    }
}
