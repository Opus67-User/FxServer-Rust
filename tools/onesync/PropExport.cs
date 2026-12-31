using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Tasks;
using CodeWalker.GameFiles;
using CodeWalker.World;
using SharpDX;

public sealed class PropExport
{
    private const uint Dynamic = 1 << 17;
    private const uint Fixed = 1 << 5;
    private const uint Door = 1 << 26;
    private const uint CollisionDisabled = 1 << 2;
    private const uint Scripted = 1;
    private const float Tolerance = 0.35f;
    private const float MinimumWidth = 0.4f;
    private const float MinimumHeight = 0.5f;
    private const uint ShadowOnly = 83630553;
    private const int MaximumTriangles = 65535;
    private const int Sides = 6;
    private const int Workers = 4;
    private const int Leaf = 8;
    private const int PartTriangles = 4096;
    private const float SmallestWall = 0.75f;
    private const float LowestWall = 1;
    private const float Cell = 64;
    private const float Region = 512;

    private struct Face
    {
        public Vector3 A;
        public Vector3 B;
        public Vector3 C;
    }

    private sealed class Model
    {
        public uint Hash;
        public bool Movable;
        public bool Shell;
        public DrawableBase Drawable;
        public Bounds Bound;
        public Face[] Faces;
    }

    private sealed class Room
    {
        public uint Map;
        public bool Scripted;
        public YmapEntityDef Entity;
        public uint[] Variants;
    }

    private sealed class Scenery
    {
        public uint Map;
        public YmapEntityDef Entity;
        public BoundingBox Box;
    }

    private sealed class Collision
    {
        public Face[] Open;
        public Surface Solid;
    }

    private readonly GameFileCache cache;
    private readonly List<Model> models = new List<Model>();
    private readonly Dictionary<uint, int> indices = new Dictionary<uint, int>();
    private readonly Dictionary<string, List<int>> shells = new Dictionary<string, List<int>>();
    private readonly List<Room> rooms = new List<Room>();
    private readonly SortedDictionary<uint, List<int>> walls = new SortedDictionary<uint, List<int>>();
    private int examined;
    private int failed;

    private PropExport(string game)
    {
        GTA5Keys.LoadFromPath(game, false, null);
        cache = new GameFileCache(512 * 1024 * 1024, 10.0, game, false, "", false, "");
        cache.EnableDlc = cache.LoadArchetypes = true;
        cache.LoadVehicles = cache.LoadPeds = cache.LoadAudio = false;
        cache.BuildExtendedJenkIndex = cache.DoFullStringIndex = false;
        cache.Init(delegate { }, delegate { });
    }

    public static void Build(string game, string destination)
    {
        var export = new PropExport(game);
        export.Models();
        int props = export.models.Count;
        export.Shells();
        export.Walls();
        var shapes = new MemoryStream();
        var index = new MemoryStream();
        var writer = new BinaryWriter(index);
        writer.Write(export.models.Count);
        foreach (var model in export.models)
        {
            var shape = Compress(Shape(model));
            writer.Write(model.Hash);
            writer.Write((ushort)(model.Movable ? 1 : model.Shell ? 2 : 0));
            writer.Write((ushort)model.Faces.Length);
            writer.Write((uint)shapes.Length);
            writer.Write(shape.Length);
            shapes.Write(shape, 0, shape.Length);
        }
        int placed = export.Placements(writer);
        writer.Flush();
        if (export.models.Count == 0 || placed == 0) throw new InvalidDataException("No props with collision found.");
        Save(index.ToArray(), shapes.ToArray(), destination);
        Console.WriteLine("{0} of {1} prop models, {2} interior shells, {3} drawn wall triangles, {4} triangles, {5} placements, {6} unreadable", props,
            export.examined, export.shells.Values.Count(parts => parts.Count != 0),
            export.walls.Values.Sum(parts => parts.Sum(part => export.models[part].Faces.Length)), export.models.Sum(m => m.Faces.Length), placed, export.failed);
    }

    private static byte[] Shape(Model model)
    {
        var shape = new MemoryStream();
        var writer = new BinaryWriter(shape);
        foreach (var face in model.Faces)
        {
            Write(writer, face.A);
            Write(writer, face.B);
            Write(writer, face.C);
        }
        writer.Flush();
        return shape.ToArray();
    }

    private static byte[] Compress(byte[] data)
    {
        var compressed = new MemoryStream();
        using (var deflate = new DeflateStream(compressed, CompressionMode.Compress, true)) deflate.Write(data, 0, data.Length);
        return compressed.ToArray();
    }

    private static void Save(byte[] index, byte[] shapes, string destination)
    {
        var compressed = Compress(index);
        var body = new byte[compressed.Length + shapes.Length];
        compressed.CopyTo(body, 0);
        shapes.CopyTo(body, compressed.Length);
        string temporary = destination + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            using (var writer = new BinaryWriter(new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None)))
            {
                writer.Write(Encoding.ASCII.GetBytes("FXPROPS1"));
                writer.Write(index.Length);
                writer.Write(compressed.Length);
                using (var hash = SHA256.Create()) writer.Write(hash.ComputeHash(body));
                writer.Write(body);
            }
            if (File.Exists(destination)) File.Replace(temporary, destination, null);
            else File.Move(temporary, destination);
        }
        finally
        {
            if (File.Exists(temporary)) File.Delete(temporary);
        }
    }

    private void Models()
    {
        var hashes = new HashSet<uint>();
        foreach (var types in cache.YtypDict.Values)
        {
            if (types == null || types.AllArchetypes == null) continue;
            foreach (var archetype in types.AllArchetypes) hashes.Add(archetype.Hash.Hash);
        }
        var loaded = hashes.OrderBy(h => h).Select(Load).Where(m => m != null);
        foreach (var model in loaded.AsParallel().AsOrdered().WithDegreeOfParallelism(Workers)
            .WithMergeOptions(ParallelMergeOptions.NotBuffered).Select(Convert))
        {
            examined++;
            if (model.Faces.Length == 0) continue;
            indices.Add(model.Hash, models.Count);
            models.Add(model);
        }
    }

    private void Shells()
    {
        var files = new Dictionary<uint, uint[]>();
        foreach (var manifest in cache.AllManifests)
            foreach (var interior in manifest.Interiors ?? new YmfInterior[0])
                files[interior.Interior.Name.Hash] = interior.Bounds.Select(name => name.Hash).ToArray();
        foreach (var map in Maps())
            foreach (var entity in Interiors(map.Value))
                rooms.Add(new Room { Map = map.Key, Scripted = IsScripted(map.Value), Entity = entity });
        foreach (var place in rooms.GroupBy(room => room.Scripted ? room.Entity.Position.ToString() : ""))
            foreach (var room in place)
                room.Variants = room.Scripted
                    ? place.Select(other => ArchetypeHash(other.Entity)).Distinct().OrderBy(hash => hash).ToArray()
                    : new[] { ArchetypeHash(room.Entity) };
        var collisions = new Dictionary<uint, Face[]>();
        foreach (var room in rooms)
        {
            string key = ShellKey(room);
            if (shells.ContainsKey(key)) continue;
            foreach (uint hash in room.Variants)
                if (!collisions.ContainsKey(hash)) collisions.Add(hash, InteriorFaces(hash, files));
            var faces = CommonFaces(room.Variants.Select(hash => collisions[hash]).ToArray());
            shells.Add(key, Parts("interior_shell_" + key, faces, true));
        }
    }

    private List<int> Parts(string name, Face[] faces, bool shell)
    {
        var parts = new List<int>();
        Order(faces, 0, faces.Length);
        for (int start = 0; start < faces.Length; start += PartTriangles)
        {
            parts.Add(models.Count);
            models.Add(new Model
            {
                Hash = JenkHash.GenHash(name + "_" + start),
                Shell = shell,
                Faces = faces.Skip(start).Take(PartTriangles).ToArray()
            });
        }
        return parts;
    }

    private void Walls()
    {
        var space = new Space();
        space.Init(cache, delegate { });
        var min = new Vector3(-28000);
        var max = new Vector3(28000);
        var items = space.BoundsStore.GetItems(ref min, ref max, null).Where(item => (item.Layer & 255) <= 1)
            .GroupBy(item => item.Name.Hash).Select(same => same.First()).ToList();
        var scenery = SceneryCells();
        var found = new ConcurrentBag<KeyValuePair<uint, Face>>();
        var regions = items.GroupBy(item => CellOf(item.Min, Region)).OrderByDescending(region => region.Count());
        Parallel.ForEach(Partitioner.Create(regions, EnumerablePartitionerOptions.NoBuffering), new ParallelOptions { MaxDegreeOfParallelism = Workers }, region =>
        {
            var collisions = new Dictionary<uint, Collision>();
            var surfaces = new Dictionary<uint, Surface>();
            foreach (var item in region)
            {
                var open = Cached(collisions, item.Name.Hash, ReadCollision).Open;
                if (open.Length == 0) continue;
                var box = new BoundingBox(item.Min, item.Max);
                var around = items.Where(other => box.Intersects(new BoundingBox(other.Min, other.Max))).ToArray();
                foreach (var face in open)
                {
                    uint map;
                    if (IsDrawn(face, scenery, surfaces, out map)
                        && !around.Any(other => Cached(collisions, other.Name.Hash, ReadCollision).Solid.Covers(face)))
                        found.Add(new KeyValuePair<uint, Face>(map, face));
                }
            }
        });
        foreach (var map in found.GroupBy(wall => wall.Key).OrderBy(map => map.Key))
            walls.Add(map.Key, Parts("drawn_walls_" + map.Key, map.Select(wall => wall.Value)
                .OrderBy(face => face.A.X).ThenBy(face => face.A.Y).ThenBy(face => face.A.Z)
                .ThenBy(face => face.B.X).ThenBy(face => face.B.Y).ThenBy(face => face.B.Z)
                .ThenBy(face => face.C.X).ThenBy(face => face.C.Y).ThenBy(face => face.C.Z).ToArray(), false));
    }

    private static T Cached<T>(Dictionary<uint, T> known, uint hash, Func<uint, T> read)
    {
        T value;
        if (!known.TryGetValue(hash, out value)) known.Add(hash, value = read(hash));
        return value;
    }

    private Collision ReadCollision(uint hash)
    {
        var solid = new List<Face>();
        var open = new List<Face>();
        var entry = cache.GetYbnEntry(hash);
        var file = entry == null ? null : cache.RpfMan.GetFile<YbnFile>(entry);
        if (file != null && file.Bounds != null) Visit(file.Bounds, Matrix.Identity, true, solid, open);
        return new Collision
        {
            Solid = new Surface(solid.ToArray()),
            Open = OneSided(open.Where(IsWall))
        };
    }

    private static bool IsWall(Face face)
    {
        var normal = Vector3.Cross(face.B - face.A, face.C - face.A);
        float size = normal.Length();
        float height = Math.Max(face.A.Z, Math.Max(face.B.Z, face.C.Z)) - Math.Min(face.A.Z, Math.Min(face.B.Z, face.C.Z));
        return size >= 2 * SmallestWall && height >= LowestWall && Math.Abs(normal.Z) < 0.7f * size;
    }

    private static Face[] OneSided(IEnumerable<Face> faces)
    {
        var kept = new Dictionary<Tuple<int, int, int>, List<Face>>();
        var walls = new List<Face>();
        foreach (var face in faces)
        {
            var center = (face.A + face.B + face.C) / 3;
            var normal = Vector3.Cross(face.B - face.A, face.C - face.A);
            var near = from x in new[] { -1, 0, 1 } from y in new[] { -1, 0, 1 } from z in new[] { -1, 0, 1 }
                let cell = Tuple.Create((int)Math.Floor(center.X) + x, (int)Math.Floor(center.Y) + y, (int)Math.Floor(center.Z) + z)
                where kept.ContainsKey(cell) from other in kept[cell] select other;
            if (near.Any(other => IsBackOf(other, center, normal))) continue;
            var own = Tuple.Create((int)Math.Floor(center.X), (int)Math.Floor(center.Y), (int)Math.Floor(center.Z));
            if (!kept.ContainsKey(own)) kept.Add(own, new List<Face>());
            kept[own].Add(face);
            walls.Add(face);
        }
        return walls.ToArray();
    }

    private static bool IsBackOf(Face other, Vector3 center, Vector3 normal)
    {
        var back = Vector3.Cross(other.B - other.A, other.C - other.A);
        float ratio = back.Length() / normal.Length();
        return ratio > 0.9f && ratio < 1.1f && Vector3.Distance((other.A + other.B + other.C) / 3, center) < Tolerance
            && Math.Abs(Vector3.Dot(back, normal)) > 0.95f * back.Length() * normal.Length();
    }

    private Dictionary<Tuple<int, int>, List<Scenery>> SceneryCells()
    {
        var cells = new Dictionary<Tuple<int, int>, List<Scenery>>();
        foreach (var pair in Maps())
        {
            if (IsScripted(pair.Value)) continue;
            pair.Value.InitYmapEntityArchetypes(cache);
            foreach (var entity in pair.Value.AllEntities.Where(IsScenery))
            {
                var place = new Scenery { Map = pair.Key, Entity = entity, Box = new BoundingBox(entity.BBMin, entity.BBMax) };
                var first = CellOf(entity.BBMin, Cell);
                var last = CellOf(entity.BBMax, Cell);
                for (int x = first.Item1; x <= last.Item1; x++)
                    for (int y = first.Item2; y <= last.Item2; y++)
                    {
                        var cell = Tuple.Create(x, y);
                        if (!cells.ContainsKey(cell)) cells.Add(cell, new List<Scenery>());
                        cells[cell].Add(place);
                    }
            }
        }
        return cells;
    }

    private static Tuple<int, int> CellOf(Vector3 point, float size)
    {
        return Tuple.Create((int)Math.Floor(point.X / size), (int)Math.Floor(point.Y / size));
    }

    private bool IsScenery(YmapEntityDef entity)
    {
        var level = entity._CEntityDef.lodLevel;
        if (entity.IsMlo || entity.Archetype == null || !cache.YdrDict.ContainsKey(ArchetypeHash(entity))
            || level != rage__eLodType.LODTYPES_DEPTH_HD && level != rage__eLodType.LODTYPES_DEPTH_ORPHANHD) return false;
        uint flags = entity.Archetype._BaseArchetypeDef.flags;
        return (flags & Door) == 0 && ((flags & Dynamic) == 0 || (flags & Fixed) != 0);
    }

    private bool IsDrawn(Face face, Dictionary<Tuple<int, int>, List<Scenery>> cells, Dictionary<uint, Surface> surfaces, out uint map)
    {
        var min = new Vector3(float.MaxValue);
        var max = new Vector3(float.MinValue);
        Extend(face, ref min, ref max);
        var box = new BoundingBox(min - Tolerance, max + Tolerance);
        List<Scenery> around;
        map = 0;
        if (!cells.TryGetValue(CellOf((min + max) * 0.5f, Cell), out around)) return false;
        foreach (var place in around)
        {
            if (!place.Box.Intersects(box)) continue;
            var surface = Cached(surfaces, ArchetypeHash(place.Entity), ReadSurface);
            var turn = Quaternion.Invert(place.Entity.Orientation);
            var local = new Face { A = Local(face.A, place.Entity, turn), B = Local(face.B, place.Entity, turn), C = Local(face.C, place.Entity, turn) };
            if (!surface.Covers(local)) continue;
            map = place.Map;
            return true;
        }
        return false;
    }

    private static Vector3 Local(Vector3 point, YmapEntityDef entity, Quaternion turn)
    {
        var local = Vector3.Transform(point - entity.Position, turn);
        return new Vector3(local.X / entity._CEntityDef.scaleXY, local.Y / entity._CEntityDef.scaleXY, local.Z / entity._CEntityDef.scaleZ);
    }

    private Surface ReadSurface(uint hash)
    {
        YdrFile file = null;
        try { file = cache.RpfMan.GetFile<YdrFile>(cache.YdrDict[hash]); }
        catch (Exception) { }
        return file == null || file.Drawable == null ? new Surface(new Face[0]) : new Surface(file.Drawable);
    }

    private static string ShellKey(Room room)
    {
        return String.Join("_", room.Variants);
    }

    private Face[] InteriorFaces(uint hash, Dictionary<uint, uint[]> files)
    {
        uint[] names;
        if (!files.TryGetValue(hash, out names)) names = new[] { hash };
        var faces = new List<Face>();
        foreach (uint name in names)
        {
            var entry = cache.GetYbnEntry(name);
            if (entry == null) continue;
            var file = cache.RpfMan.GetFile<YbnFile>(entry);
            if (file == null || file.Bounds == null) failed++;
            else Visit(file.Bounds, Matrix.Identity, true, faces);
        }
        return faces.ToArray();
    }

    private static Face[] CommonFaces(Face[][] variants)
    {
        var others = variants.Skip(1).Select(faces => new Surface((Face[])faces.Clone())).ToArray();
        return variants[0].Where(face => others.All(other => other.Covers(face))).ToArray();
    }

    private static bool IsScripted(YmapFile map)
    {
        return (map._CMapData.flags & Scripted) != 0;
    }

    private IEnumerable<KeyValuePair<uint, YmapFile>> Maps()
    {
        foreach (var pair in cache.YmapDict.Concat(cache.AllYmapsDict.Where(p => !cache.YmapDict.ContainsKey(p.Key))).OrderBy(p => p.Key))
        {
            YmapFile map = null;
            try { map = cache.RpfMan.GetFile<YmapFile>(pair.Value); }
            catch (Exception) { failed++; }
            if (map != null && map.AllEntities != null && (cache.YmapDict.ContainsKey(pair.Key) || IsScripted(map)))
                yield return new KeyValuePair<uint, YmapFile>(pair.Key, map);
        }
    }

    private static IEnumerable<YmapEntityDef> Interiors(YmapFile map)
    {
        return map.AllEntities.Where(entity => entity.MloInstance != null);
    }

    private static uint ArchetypeHash(YmapEntityDef entity)
    {
        return entity._CEntityDef.archetypeName.Hash;
    }

    private Model Load(uint hash)
    {
        var archetype = cache.GetArchetype(hash);
        if (archetype == null) return null;
        var definition = archetype._BaseArchetypeDef;
        if ((definition.flags & Door) != 0) return null;
        var model = new Model
        {
            Hash = hash,
            Movable = (definition.flags & Dynamic) != 0 && (definition.flags & Fixed) == 0
        };
        RpfFileEntry entry;
        try
        {
            if (definition.assetType == rage__fwArchetypeDef__eAssetType.ASSET_TYPE_FRAGMENT && cache.YftDict.TryGetValue(hash, out entry))
            {
                var file = cache.RpfMan.GetFile<YftFile>(entry);
                if (file == null || file.Fragment == null) return null;
                model.Drawable = file.Fragment.Drawable;
                var physics = file.Fragment.PhysicsLODGroup;
                if (physics != null && physics.PhysicsLOD1 != null) model.Bound = physics.PhysicsLOD1.Bound;
            }
            else if (definition.physicsDictionary.Hash != 0 && cache.YdrDict.TryGetValue(hash, out entry))
            {
                var file = cache.RpfMan.GetFile<YdrFile>(entry);
                if (file == null || file.Drawable == null) return null;
                model.Drawable = file.Drawable;
                model.Bound = file.Drawable.Bound;
            }
        }
        catch (Exception)
        {
            failed++;
            return null;
        }
        return model.Drawable == null || model.Bound == null ? null : model;
    }

    private static Model Convert(Model model)
    {
        var collision = new List<Face>();
        Visit(model.Bound, Matrix.Identity, true, collision);
        var faces = new Face[0];
        if (collision.Count != 0) faces = collision.Where(new Surface(model.Drawable).Covers).ToArray();
        var min = new Vector3(float.MaxValue);
        var max = new Vector3(float.MinValue);
        foreach (var face in faces) Extend(face, ref min, ref max);
        var size = max - min;
        bool usable = faces.Length != 0 && faces.Length <= MaximumTriangles
            && Math.Max(size.X, size.Y) >= MinimumWidth && size.Z >= MinimumHeight;
        if (usable) Order(faces, 0, faces.Length);
        model.Faces = usable ? faces : new Face[0];
        model.Drawable = null;
        model.Bound = null;
        return model;
    }

    private static void Extend(Face face, ref Vector3 min, ref Vector3 max)
    {
        min = Vector3.Min(min, Vector3.Min(face.A, Vector3.Min(face.B, face.C)));
        max = Vector3.Max(max, Vector3.Max(face.A, Vector3.Max(face.B, face.C)));
    }

    private static void Order(Face[] faces, int start, int count)
    {
        if (count <= Leaf) return;
        var min = new Vector3(float.MaxValue);
        var max = new Vector3(float.MinValue);
        for (int i = start; i < start + count; i++) Extend(faces[i], ref min, ref max);
        var size = max - min;
        int axis = size.X >= size.Y && size.X >= size.Z ? 0 : size.Y >= size.Z ? 1 : 2;
        var keys = new float[count];
        for (int i = 0; i < count; i++)
        {
            var face = faces[start + i];
            keys[i] = face.A[axis] + face.B[axis] + face.C[axis];
        }
        var part = new Face[count];
        Array.Copy(faces, start, part, 0, count);
        Array.Sort(keys, part);
        Array.Copy(part, 0, faces, start, count);
        Order(faces, start, count / 2);
        Order(faces, start + count / 2, count - count / 2);
    }

    private int Placements(BinaryWriter writer)
    {
        var groups = new List<KeyValuePair<uint[], List<KeyValuePair<int, YmapEntityDef>>>>();
        foreach (var pair in Maps())
        {
            if (IsScripted(pair.Value)) continue;
            pair.Value.InitYmapEntityArchetypes(cache);
            Group(groups, pair.Key, 0, Placed(pair.Value.AllEntities));
            foreach (var entity in Interiors(pair.Value))
                if (entity.IsMlo && entity.MloInstance.Entities != null)
                    Group(groups, pair.Key, ArchetypeHash(entity), Placed(entity.MloInstance.Entities));
        }
        foreach (var room in rooms)
        {
            if (room.Scripted) Scale(room.Entity, 0);
            Group(groups, room.Map, ArchetypeHash(room.Entity),
                shells[ShellKey(room)].Select(index => new KeyValuePair<int, YmapEntityDef>(index, room.Entity)));
        }
        var world = new YmapEntityDef { Orientation = Quaternion.Identity };
        Scale(world, 1);
        foreach (var map in walls)
            Group(groups, map.Key, 0, map.Value.Select(index => new KeyValuePair<int, YmapEntityDef>(index, world)));
        writer.Write(groups.Count);
        int count = 0;
        foreach (var group in groups)
        {
            writer.Write(group.Key[0]);
            writer.Write(group.Key[1]);
            writer.Write(group.Value.Count);
            foreach (var placement in group.Value)
            {
                var entity = placement.Value;
                writer.Write(placement.Key);
                Write(writer, entity.Position);
                writer.Write(entity.Orientation.X);
                writer.Write(entity.Orientation.Y);
                writer.Write(entity.Orientation.Z);
                writer.Write(entity.Orientation.W);
                writer.Write(entity._CEntityDef.scaleXY);
                writer.Write(entity._CEntityDef.scaleZ);
            }
            count += group.Value.Count;
        }
        return count;
    }

    private static void Scale(YmapEntityDef entity, float scale)
    {
        var definition = entity._CEntityDef;
        definition.scaleXY = scale;
        definition.scaleZ = 1;
        entity._CEntityDef = definition;
    }

    private IEnumerable<KeyValuePair<int, YmapEntityDef>> Placed(YmapEntityDef[] entities)
    {
        return entities.Where(entity => !entity.IsMlo
            && (entity._CEntityDef.flags & CollisionDisabled) == 0
            && indices.ContainsKey(ArchetypeHash(entity)))
            .Select(entity => new KeyValuePair<int, YmapEntityDef>(indices[ArchetypeHash(entity)], entity));
    }

    private static void Group(List<KeyValuePair<uint[], List<KeyValuePair<int, YmapEntityDef>>>> groups, uint map, uint interior,
        IEnumerable<KeyValuePair<int, YmapEntityDef>> placements)
    {
        var kept = placements.ToList();
        if (kept.Count != 0)
            groups.Add(new KeyValuePair<uint[], List<KeyValuePair<int, YmapEntityDef>>>(new[] { map, interior }, kept));
    }

    private static void Write(BinaryWriter writer, Vector3 point)
    {
        writer.Write(point.X);
        writer.Write(point.Y);
        writer.Write(point.Z);
    }

    private static bool Opaque(int material, int flags)
    {
        return (flags & 4) == 0 && (material <= 45 || material >= 47 && material <= 49 || material >= 53 && material <= 60
            || material == 63 || material >= 66 && material <= 79 || material >= 81 && material <= 88
            || material >= 92 && material <= 110 || material == 114 || material >= 116 && material <= 118 || material == 124
            || material >= 132 && material <= 134 || material == 145 || material >= 174 && material <= 175
            || material >= 177 && material <= 179 || material >= 181 && material <= 182);
    }

    private static void Visit(Bounds bound, Matrix parent, bool root, List<Face> faces, List<Face> open = null)
    {
        var composite = bound as BoundComposite;
        if (composite != null)
        {
            if (composite.Children == null || composite.Children.data_items == null) return;
            foreach (var child in composite.Children.data_items)
                if (child != null) Visit(child, child is BoundGeometry ? parent : child.Transform * parent, false, faces, open);
            return;
        }
        var flags = bound.CompositeFlags1.Flags1;
        if (!root && flags != 0 && (flags & EBoundCompositeFlags.MAP_WEAPON) == 0) faces = open;
        if (faces == null) return;
        var geometry = bound as BoundGeometry;
        if (geometry != null)
        {
            if (geometry.Polygons != null)
                foreach (var polygon in geometry.Polygons) Polygon(polygon, parent, faces, open);
            return;
        }
        if (!Opaque(bound.MaterialIndex, bound.PolyFlags)) faces = open;
        if (faces == null) return;
        var center = (bound.BoxMin + bound.BoxMax) * 0.5f;
        var half = (bound.BoxMax - bound.BoxMin) * 0.5f;
        if (bound is BoundBox) Box(parent, center, new Vector3(half.X, 0, 0), new Vector3(0, half.Y, 0), new Vector3(0, 0, half.Z), faces);
        else if (bound is BoundCylinder || bound is BoundCapsule)
        {
            float radius = Math.Min(half.X, half.Z);
            float length = bound is BoundCapsule ? half.Y - radius : half.Y;
            var axis = new Vector3(0, length, 0);
            Prism(parent, center - axis, center + axis, radius, faces);
        }
    }

    private static void Polygon(BoundPolygon polygon, Matrix parent, List<Face> faces, List<Face> open)
    {
        if (!Opaque(polygon.Material.Type.Index, (int)(ushort)polygon.Material.Flags)) faces = open;
        if (faces == null) return;
        var triangle = polygon as BoundPolygonTriangle;
        var box = polygon as BoundPolygonBox;
        var cylinder = polygon as BoundPolygonCylinder;
        var capsule = polygon as BoundPolygonCapsule;
        if (triangle != null) Add(faces, parent, triangle.Vertex1, triangle.Vertex2, triangle.Vertex3);
        else if (cylinder != null) Prism(parent, cylinder.Vertex1, cylinder.Vertex2, cylinder.cylinderRadius, faces);
        else if (capsule != null) Prism(parent, capsule.Vertex1, capsule.Vertex2, capsule.capsuleRadius, faces);
        else if (box != null)
        {
            var a = box.Vertex1;
            var b = box.Vertex2;
            var c = box.Vertex3;
            var d = box.Vertex4;
            Box(parent, (a + b + c + d) * 0.25f, (a + b - c - d) * 0.25f, (a + c - b - d) * 0.25f, (a + d - b - c) * 0.25f, faces);
        }
    }

    private static void Box(Matrix parent, Vector3 center, Vector3 x, Vector3 y, Vector3 z, List<Face> faces)
    {
        foreach (var axes in new[] { new[] { x, y, z }, new[] { y, z, x }, new[] { z, x, y } })
            foreach (float side in new[] { -1f, 1f })
            {
                var middle = center + axes[2] * side;
                var a = middle - axes[0] - axes[1];
                var b = middle + axes[0] - axes[1];
                var c = middle + axes[0] + axes[1];
                var d = middle - axes[0] + axes[1];
                Add(faces, parent, a, b, c);
                Add(faces, parent, a, c, d);
            }
    }

    private static void Prism(Matrix parent, Vector3 from, Vector3 to, float radius, List<Face> faces)
    {
        var axis = to - from;
        if (radius <= 0 || axis.LengthSquared() < 1e-6f) return;
        axis.Normalize();
        var side = Vector3.Cross(axis, Math.Abs(axis.Z) < 0.9f ? Vector3.UnitZ : Vector3.UnitX);
        side.Normalize();
        var other = Vector3.Cross(axis, side);
        var ring = new Vector3[Sides];
        for (int i = 0; i < Sides; i++)
        {
            double angle = Math.PI * 2 * i / Sides;
            ring[i] = (side * (float)Math.Cos(angle) + other * (float)Math.Sin(angle)) * radius;
        }
        for (int i = 0; i < Sides; i++)
        {
            var a = ring[i];
            var b = ring[(i + 1) % Sides];
            Add(faces, parent, from + a, from + b, to + b);
            Add(faces, parent, from + a, to + b, to + a);
            Add(faces, parent, from, from + a, from + b);
            Add(faces, parent, to, to + a, to + b);
        }
    }

    private static void Add(List<Face> faces, Matrix parent, Vector3 a, Vector3 b, Vector3 c)
    {
        faces.Add(new Face
        {
            A = Vector3.TransformCoordinate(a, parent),
            B = Vector3.TransformCoordinate(b, parent),
            C = Vector3.TransformCoordinate(c, parent)
        });
    }

    private sealed class Surface
    {
        private readonly Face[] faces;
        private readonly List<BoundingBox> nodes = new List<BoundingBox>();
        private readonly List<int> ends = new List<int>();

        public Surface(DrawableBase drawable)
        {
            var visible = new List<Face>();
            var models = drawable.DrawableModels == null ? null : drawable.DrawableModels.High ?? drawable.DrawableModels.Med;
            var bones = drawable.Skeleton != null && drawable.Skeleton.Bones != null ? drawable.Skeleton.Bones.Items : null;
            foreach (var model in models ?? new DrawableModel[0])
            {
                if (model == null || model.Geometries == null) continue;
                var transform = Matrix.Identity;
                if (bones != null && model.HasSkin == 0 && model.BoneIndex < bones.Length) transform = bones[model.BoneIndex].AbsTransform;
                foreach (var geometry in model.Geometries) Read(geometry, transform, visible);
            }
            faces = visible.ToArray();
            Order(faces, 0, faces.Length);
            Index(0, faces.Length);
        }

        public Surface(Face[] visible)
        {
            faces = visible;
            Order(faces, 0, faces.Length);
            Index(0, faces.Length);
        }

        private void Index(int start, int count)
        {
            var min = new Vector3(float.MaxValue);
            var max = new Vector3(float.MinValue);
            for (int i = start; i < start + count; i++) Extend(faces[i], ref min, ref max);
            int node = nodes.Count;
            nodes.Add(new BoundingBox(min, max));
            ends.Add(0);
            if (count > Leaf)
            {
                Index(start, count / 2);
                Index(start + count / 2, count - count / 2);
            }
            ends[node] = nodes.Count;
        }

        private static void Read(DrawableGeometry geometry, Matrix transform, List<Face> faces)
        {
            if (geometry == null || geometry.Shader == null || geometry.Shader.RenderBucket != 0
                || geometry.Shader.FileName.Hash == ShadowOnly) return;
            if (geometry.VertexData == null || geometry.IndexBuffer == null || geometry.IndexBuffer.Indices == null) return;
            var indices = geometry.IndexBuffer.Indices;
            var points = new Vector3[geometry.VertexData.VertexCount];
            for (int i = 0; i < points.Length; i++)
                points[i] = Vector3.TransformCoordinate(geometry.VertexData.GetVector3(i, 0), transform);
            for (int i = 0; i + 2 < indices.Length; i += 3)
                faces.Add(new Face { A = points[indices[i]], B = points[indices[i + 1]], C = points[indices[i + 2]] });
        }

        public bool Covers(Face face)
        {
            var normal = Vector3.Cross(face.B - face.A, face.C - face.A);
            float size = normal.Length();
            if (size < 1e-6f) return false;
            normal *= Tolerance / size;
            int steps = Math.Min(12, Math.Max(2, (int)Math.Ceiling(Math.Sqrt(size) / 0.4)));
            int count = 0;
            int covered = 0;
            for (int i = 0; i < steps; i++)
                for (int j = 0; j < steps - i; j++)
                {
                    float u = (i + 1f / 3) / steps;
                    float v = (j + 1f / 3) / steps;
                    var point = face.A + (face.B - face.A) * u + (face.C - face.A) * v;
                    count++;
                    if (Near(point - normal, normal * 2, 0, 0, faces.Length)) covered++;
                }
            return covered * 4 >= count * 3;
        }

        private bool Near(Vector3 origin, Vector3 direction, int node, int start, int count)
        {
            var box = nodes[node];
            var end = origin + direction;
            for (int axis = 0; axis < 3; axis++)
                if (Math.Min(origin[axis], end[axis]) > box.Maximum[axis] || Math.Max(origin[axis], end[axis]) < box.Minimum[axis]) return false;
            if (count <= Leaf)
            {
                for (int i = start; i < start + count; i++)
                    if (Crosses(origin, direction, faces[i])) return true;
                return false;
            }
            return Near(origin, direction, node + 1, start, count / 2)
                || Near(origin, direction, ends[node + 1], start + count / 2, count - count / 2);
        }

        private static bool Crosses(Vector3 origin, Vector3 direction, Face face)
        {
            var ab = face.B - face.A;
            var ac = face.C - face.A;
            var normal = Vector3.Cross(direction, ac);
            float determinant = Vector3.Dot(ab, normal);
            if (Math.Abs(determinant) < 1e-9f) return false;
            var offset = origin - face.A;
            float u = Vector3.Dot(offset, normal) / determinant;
            var q = Vector3.Cross(offset, ab);
            float v = Vector3.Dot(direction, q) / determinant;
            float t = Vector3.Dot(ac, q) / determinant;
            return u >= -0.01f && v >= -0.01f && u + v <= 1.01f && t >= 0 && t <= 1;
        }
    }
}
