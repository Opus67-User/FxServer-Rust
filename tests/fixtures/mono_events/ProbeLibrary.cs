public static class ProbeLibrary
{
    public static int Twice(int value)
    {
        var assembly = typeof(ProbeLibrary).Assembly;
        if (assembly.GetName().Name != "ProbeLibrary")
            throw new System.InvalidOperationException("Unexpected dependency");
        try
        {
            System.IO.File.ReadAllBytes(assembly.Location);
            throw new System.InvalidOperationException("Unexpected file read permission");
        }
        catch (System.Security.SecurityException) { }
        return value * 2;
    }
}
