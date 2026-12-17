using CitizenFX.Core;
using System;
using System.Security;
using System.Security.Permissions;

public sealed class Permissions : BaseScript
{
    public Permissions()
    {
        Denied(new ReflectionPermission(ReflectionPermissionFlag.MemberAccess));
        Denied(new SecurityPermission(SecurityPermissionFlag.SkipVerification));
        Denied(new SecurityPermission(SecurityPermissionFlag.UnmanagedCode));
        Debug.WriteLine("restricted");
    }

    private static void Denied(IPermission permission)
    {
        try { permission.Demand(); }
        catch (SecurityException) { return; }
        throw new InvalidOperationException("Unexpected permission");
    }
}
