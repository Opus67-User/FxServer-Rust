using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using CodeWalker.GameFiles;
using CodeWalker.World;
using SharpDX;

public sealed class CollisionExport
{
    private readonly BinaryWriter output;
    private int files;
    private int triangles;
    private int skipped;

    private CollisionExport(BinaryWriter writer)
    {
        output = writer;
    }

    public static void Build(string game, string directory, string destination)
    {
        var loose = new SortedDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        if (!String.IsNullOrEmpty(directory))
        {
            foreach (var path in Directory.GetFiles(directory, "*.ybn"))
                loose.Add(Path.GetFileName(path), path);
        }
        string temporary = destination + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            using (var stream = new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None, 1024 * 1024))
            using (var writer = new BinaryWriter(stream))
            {
                var export = new CollisionExport(writer);
                writer.Write(Encoding.ASCII.GetBytes("FXLOS001"));
                writer.Write(0);
                if (!String.IsNullOrEmpty(game)) export.World(game, loose);
                foreach (var path in loose.Values)
                {
                    var file = new YbnFile();
                    file.Load(File.ReadAllBytes(path));
                    export.Add(file, path);
                }
                if (export.triangles == 0) throw new InvalidDataException("No collision triangles found.");
                stream.Position = 8;
                writer.Write(export.triangles);
                Console.WriteLine("{0} YBN files, {1} triangles, {2} unsupported primitives", export.files, export.triangles, export.skipped);
            }
            if (File.Exists(destination)) File.Replace(temporary, destination, null);
            else File.Move(temporary, destination);
        }
        finally
        {
            if (File.Exists(temporary)) File.Delete(temporary);
        }
    }

    private void World(string game, IDictionary<string, string> loose)
    {
        GTA5Keys.LoadFromPath(game, false, null);
        var cache = new GameFileCache(128 * 1024 * 1024, 10.0, game, false, "", false, "");
        cache.EnableDlc = true;
        cache.LoadArchetypes = cache.LoadVehicles = cache.LoadPeds = cache.LoadAudio = false;
        cache.BuildExtendedJenkIndex = cache.DoFullStringIndex = false;
        Action<string> quiet = delegate { };
        cache.Init(quiet, Console.Error.WriteLine);
        var space = new Space();
        space.Init(cache, quiet);
        var min = new Vector3(-28000);
        var max = new Vector3(28000);
        var seen = new HashSet<uint>();
        foreach (var item in space.BoundsStore.GetItems(ref min, ref max, null))
        {
            uint hash = item.Name.Hash;
            if ((item.Layer & 255) > 1 || !seen.Add(hash)) continue;
            var entry = cache.GetYbnEntry(hash);
            if (entry == null || loose.ContainsKey(entry.Name)) continue;
            Add(cache.RpfMan.GetFile<YbnFile>(entry), entry.Name);
        }
    }

    private void Add(YbnFile file, string name)
    {
        if (file == null || file.Bounds == null) throw new InvalidDataException("Invalid YBN " + name);
        Visit(file.Bounds, Matrix.Identity);
        files++;
    }

    private void Visit(Bounds bound, Matrix parent)
    {
        var composite = bound as BoundComposite;
        if (composite != null)
        {
            if (composite.Children == null || composite.Children.data_items == null) return;
            foreach (var child in composite.Children.data_items)
                if (child != null) Visit(child, composite.Transform * parent);
            return;
        }
        var flags = bound.CompositeFlags1.Flags1;
        if (flags != 0 && (flags & EBoundCompositeFlags.MAP_WEAPON) == 0) return;
        var geometry = bound as BoundGeometry;
        if (geometry == null || geometry.Polygons == null)
        {
            skipped++;
            return;
        }
        foreach (var polygon in geometry.Polygons)
        {
            var tri = polygon as BoundPolygonTriangle;
            var box = polygon as BoundPolygonBox;
            if (tri != null)
            {
                Triangle(tri.Material, parent, tri.Vertex1, tri.Vertex2, tri.Vertex3);
            }
            else if (box != null)
            {
                var a = box.Vertex1;
                var b = box.Vertex2;
                var c = box.Vertex3;
                var d = box.Vertex4;
                var twiceCenter = (a + b + c + d) * 0.5f;
                Face(box.Material, parent, a, b, twiceCenter - c, twiceCenter - d);
                Face(box.Material, parent, a, c, twiceCenter - b, twiceCenter - d);
                Face(box.Material, parent, a, d, twiceCenter - b, twiceCenter - c);
                Face(box.Material, parent, b, c, twiceCenter - a, twiceCenter - d);
                Face(box.Material, parent, b, d, twiceCenter - a, twiceCenter - c);
                Face(box.Material, parent, c, d, twiceCenter - a, twiceCenter - b);
            }
            else skipped++;
        }
    }

    private void Face(BoundMaterial_s material, Matrix parent, Vector3 a, Vector3 b, Vector3 c, Vector3 d)
    {
        Triangle(material, parent, a, c, b);
        Triangle(material, parent, a, b, d);
    }

    private void Triangle(BoundMaterial_s material, Matrix parent, Vector3 a, Vector3 b, Vector3 c)
    {
        output.Write(material.Type.Index);
        output.Write((byte)0);
        output.Write((ushort)material.Flags);
        Vertex(Vector3.Transform(a, parent));
        Vertex(Vector3.Transform(b, parent));
        Vertex(Vector3.Transform(c, parent));
        triangles = checked(triangles + 1);
    }

    private void Vertex(Vector4 point)
    {
        output.Write(point.X);
        output.Write(point.Y);
        output.Write(point.Z);
    }
}
