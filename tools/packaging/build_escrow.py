import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile


PROJECT = Path(__file__).resolve().parents[2]
UPSTREAM = "https://github.com/citizenfx/fivem.git"
PIN = "8cbec36a01aedf659430869cddaee6ac1c949d08"
ARTIFACTS = {
    "c666d3528bcc1f049668193d97332bc853671c92b1abd5e6e49392601b9df5c1": 38781,
    "5ee9648956501050a0e5e1c8a8b692291234f6a1be6396d46c2221f787211093": 38790,
}
COMPONENTS = """
citizen-server-impl citizen-server-instance net-base net-tcp-server net-http-server
net-packet citizen-resources-core vfs-core citizen-server-net citizen-server-main
citizen-scripting-core pool-sizes-state scripting-server
""".split()
IMPORTS = """
citizen-server-instance net-tcp-server citizen-resources-core libuv vfs-core
citizen-server-impl net-base citizen-scripting-core scripting-server
""".split()
BOOST = """
assert bind config container-hash core describe detail integer io iterator move
mp11 mpl optional predef preprocessor smart-ptr static-assert throw-exception
type-index type-traits utility winapi
""".split()
MODULES = """
concurrentqueue eabase eastl fmtlib glm msgpack-cpp nljson nng prometheus-cpp
rapidjson tbb utfcpp uvw xenium
""".split() + [f"boost-submodules/boost-{name}" for name in BOOST]
SPARSE = """
/.gitmodules
/LICENSE*
/code/client/shared/
/code/client/citicore/
/code/shared/
/code/components/*/include/
/code/tools/idl/
/code/tools/build/deps/ply-3.11-py2.py3-none-any.whl
/code/vendor/tbb.lua
/code/vendor/prometheus-cpp.lua
/code/vendor/pplx/include/
/code/vendor/prometheus-cpp/include/
/vendor/citizen_enet/include/
/vendor/citizen_util/include/
/vendor/libnode/include/node/uv/include/
""".lstrip()


def check_artifact(root):
    names = sorted(
        p.name.lower() for p in root.iterdir()
        if p.name.lower() == "components.json" or p.suffix.lower() == ".dll"
    )
    if len(names) != 100 or len(set(names)) != len(names):
        raise ValueError("Expected components.json and the original 99 Windows DLLs")
    fingerprint = hashlib.sha256()
    for name in names:
        path = root / name
        if not path.is_file() or path.is_symlink() or path.resolve().parent != root:
            raise ValueError(f"Unexpected component path {name}")
        fingerprint.update(name.encode("ascii") + b"\0")
        digest = hashlib.sha256()
        with path.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
        fingerprint.update(digest.digest())
    build = ARTIFACTS.get(fingerprint.hexdigest())
    if not build:
        raise ValueError("Expected an unmodified Windows 38781 or 38790 artifact")
    return build


def sources(cache):
    root = cache / PIN[:12] / "src"

    def git(*args, stdin=None):
        return subprocess.run(
            ["git", "-C", root, "-c", "core.longpaths=true", *args],
            text=True, input=stdin, check=True, stdout=subprocess.PIPE,
        ).stdout.strip()

    if not root.exists():
        root.mkdir(parents=True)
        git("init", "--quiet")
        git("remote", "add", "origin", UPSTREAM)
        git("config", "remote.origin.promisor", "true")
        git("config", "remote.origin.partialclonefilter", "blob:none")
    if git("remote", "get-url", "origin") != UPSTREAM:
        raise ValueError("Unexpected Cfx source repository in the cache")
    if not git("branch", "--show-current") and git("rev-parse", "HEAD") != PIN:
        raise ValueError("Unexpected Cfx source revision in the cache")
    if git("status", "--porcelain", "--untracked-files=no", "--ignore-submodules=all"):
        raise ValueError("The cached Cfx checkout has local edits")
    if git("branch", "--show-current"):
        if git("rev-list", "--all", "--max-count=1"):
            raise ValueError("Use a new empty directory for --cache")
        git("fetch", "--no-tags", "--filter=blob:none", "--depth=1", "origin", PIN)
        git("sparse-checkout", "init", "--no-cone")
        git("checkout", "--quiet", "--detach", PIN)
    if git("sparse-checkout", "list") != SPARSE.strip():
        git("sparse-checkout", "set", "--no-cone", "--stdin", stdin=SPARSE)
    if git("rev-parse", "HEAD") != PIN:
        raise ValueError("Cfx source pin mismatch")
    git("submodule", "update", "--init", "--depth", "1", "--jobs", "5", "--",
        *(f"vendor/{name}" for name in MODULES))
    if git("status", "--porcelain", "--ignore-submodules=none"):
        raise ValueError("The cached Cfx sources or submodules have local changes")
    return root


def developer_environment():
    env = {k: v for k, v in os.environ.items() if k.upper() != "CFX_BENCH_LICENSE_KEY"}
    if all(shutil.which(exe) for exe in ("cl.exe", "link.exe", "dumpbin.exe", "lib.exe")):
        if env.get("VSCMD_ARG_TGT_ARCH") == "x64":
            return env
    finder = Path(env["PROGRAMFILES(X86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    install = subprocess.check_output(
        [finder, "-latest", "-products", "*", "-requires",
         "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"],
        text=True, env=env,
    ).strip()
    if not install:
        raise ValueError("Install the x64 Visual C++ build tools and Windows SDK")
    batch = Path(install) / "Common7/Tools/VsDevCmd.bat"
    if not batch.is_file():
        raise ValueError("Missing Microsoft Visual Studio developer command prompt")
    command = "call VsDevCmd.bat -no_logo -arch=x64 -host_arch=x64 >nul && set"
    settings = subprocess.check_output(
        [env["COMSPEC"], "/d", "/u", "/c", command], env=env, cwd=batch.parent,
    ).decode("utf-16le")
    for line in settings.splitlines():
        key, sep, value = line.partition("=")
        if sep and key.upper() in ("PATH", "INCLUDE", "LIB", "LIBPATH"):
            env[key.upper()] = value
    return env


INCLUDES = [
    "code/client/shared", "code/client/citicore", "code/shared", "code/vendor/pplx/include",
    "code/vendor/prometheus-cpp/include", "vendor/prometheus-cpp/core/include",
    *(f"code/components/{name}/include" for name in COMPONENTS),
    *(f"vendor/{name}" for name in """
        fmtlib/include libnode/include/node/uv/include citizen_util/include citizen_enet/include
        tbb/include eastl/include eabase/include/Common nng/include concurrentqueue uvw/src
        xenium glm utfcpp/source rapidjson/include msgpack-cpp/include
    """.split()),
    *(f"vendor/boost-submodules/boost-{name}/include" for name in BOOST),
]
UNITS = [
    "../src/code/client/shared/EventCore.cpp",
    *(f"../src/vendor/eastl/source/{name}.cpp" for name in
      ("red_black_tree", "fixed_pool", "allocator_cfx", "hashtable")),
]


def tbb_units(root):
    names = re.findall(r'(?m)^\s*"([^"]+\.cpp)"', (root / "code/vendor/tbb.lua").read_text(encoding="utf-8"))
    return [f"vendor/tbb/src/tbb/{name}" for name in names]


def script_header(root, work, environment):
    tools = root / "code/tools"
    run_python = [sys.executable, "-B", "-c", "from xpidl import header; header.main()"]
    subprocess.run([
        *run_python, "-I", root / "code/client/citicore", "-o", work / "fxScripting.h",
        root / "code/components/citizen-scripting-core/include/fxScripting.idl",
    ], check=True, cwd=work, env={**environment, "PYTHONPATH": os.pathsep.join(
        map(str, (tools / "build/deps/ply-3.11-py2.py3-none-any.whl", tools / "idl")))})
    (work / "fxIBase.h").write_text("#pragma once\n#include <om/IBase.h>\n", encoding="ascii")


def compile_bridge(artifact, root, work, output):
    environment = developer_environment()
    common = [
        "/nologo", "/std:c++17", "/EHsc", "/MD", "/MP4", "/O2", "/Gy", "/c",
        "/D_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR",
    ]

    def run(program, *args, cwd=work, capture=False):
        executable = shutil.which(program, path=environment["PATH"])
        if not executable:
            raise ValueError(f"{program} is missing from the x64 Visual Studio toolchain")
        result = subprocess.run([executable, *args], check=True, cwd=cwd, env=environment,
                                stdout=subprocess.PIPE if capture else None)
        if capture:
            return result.stdout.decode("ascii", "replace")

    def library(name, paths, flags):
        folder = work / name
        folder.mkdir()
        run("cl.exe", *common, *flags, *paths, cwd=folder)
        run("lib.exe", "/nologo", f"/out:{name}.lib", *folder.glob("*.obj"), cwd=folder)

    for name in IMPORTS:
        exports = run("dumpbin.exe", "/nologo", "/exports", artifact / f"{name}.dll", capture=True)
        names = re.findall(r"(?m)^[ \t]*\d+\s+[A-F0-9]+\s+[A-F0-9]+\s+(\S+)", exports)
        if not names:
            raise ValueError(f"No public imports found in {name}")
        (work / f"{name}.def").write_text(
            "\n".join([f"LIBRARY {name}.dll", "EXPORTS", *names, ""]), encoding="ascii",
        )
        run("lib.exe", "/nologo", "/machine:x64", f"/def:{name}.def", f"/out:{name}.lib")

    metrics = (root / "code/vendor/prometheus-cpp.lua").read_text(encoding="utf-8")
    library("tbb", [f"../../src/{name}" for name in tbb_units(root)], [
        "/D__TBB_NO_IMPLICIT_LINKAGE=1", "/D__TBB_BUILD", "/D__TBB_DYNAMIC_LOAD_ENABLED=0",
        "/D_TBB_USE_DEBUG=0", "/D_HAS_STD_BYTE=0", "/DUSE_WINTHREAD", "/D_WIN32_WINNT=0x0601",
        "/I../../src/vendor/tbb/include", "/I../../src/vendor/tbb/src",
        "/I../../src/vendor/tbb/src/rml/include", "/I../../src/vendor/tbb/build/vs2013",
    ])
    library("metrics", [
        f"../../src/vendor/prometheus-cpp/core/{name}"
        for name in re.findall(r"(?m)^\s*'([^']+\.cc)'", metrics)
    ], [
        "/I../../src/code/vendor/prometheus-cpp/include",
        "/I../../src/vendor/prometheus-cpp/core/include",
    ])

    script_header(root, work, environment)
    defines = """
        UNICODE _UNICODE IS_FXSERVER __TBB_NO_IMPLICIT_LINKAGE=1 _WIN32_WINNT=0x0A00 WIN32
        EASTL_OPENSOURCE=1 EA_DEPRECATIONS_FOR_2024_APRIL=EA_DISABLED
        EA_DEPRECATIONS_FOR_2024_SEPT=EA_DISABLED EA_DEPRECATIONS_FOR_2025_APRIL=EA_DISABLED
        EASTL_USER_DEFINED_ALLOCATOR=1 FMT_HEADER_ONLY MSGPACK_NO_BOOST BOOST_ALL_NO_LIB
    """.split()
    units = [
        PROJECT / "src/components/escrow.cpp", PROJECT / "src/components/script_host.cpp", *UNITS,
    ]
    run("cl.exe", *common, "/Zc:__cplusplus", "/bigobj", "/Gw", "/utf-8", "/wd4834",
        *(f"/D{flag}" for flag in defines), "/I.", *(f"/I../src/{name}" for name in INCLUDES), *units)
    run("link.exe", "/nologo", "/dll", "/out:cfx-escrow.dll", "/alternatename:_wwassert=_wassert",
        "/OPT:REF", "/OPT:ICF", *(Path(unit).stem + ".obj" for unit in units),
        "metrics/metrics.lib", "tbb/tbb.lib", *(f"{name}.lib" for name in IMPORTS),
        "ws2_32.lib", "advapi32.lib", "user32.lib")
    os.replace(work / "cfx-escrow.dll", output)


LINUX_HOSTS = {
    "csharp-host": (
        ["csharp_host.cpp", "script_host.cpp"],
        "CoreRT citizen-resources-core citizen-scripting-core scripting-server vfs-core net-base",
    ),
    "license-host": (
        ["license_host.cpp", "escrow.cpp", "script_host.cpp"],
        "CoreRT citizen-server-instance citizen-server-impl net-tcp-server citizen-resources-core "
        "citizen-scripting-core scripting-server vfs-core net-base",
    ),
}


def compile_linux_hosts(artifact, root, work, output):
    environment = {k: v for k, v in os.environ.items() if k != "CFX_BENCH_LICENSE_KEY"}
    script_header(root, work, environment)
    defines = """
        IS_FXSERVER _GNU_SOURCE EASTL_OPENSOURCE=1 EASTL_USER_DEFINED_ALLOCATOR=1 FMT_HEADER_ONLY
        MSGPACK_NO_BOOST BOOST_ALL_NO_LIB
    """.split()
    compiler = ["clang++", "-std=c++17", "-O2", "-w", "-fPIC", "-march=x86-64-v2"]
    shared = work / "shared"
    shared.mkdir()
    metrics = (root / "code/vendor/prometheus-cpp.lua").read_text(encoding="utf-8")

    def compile_units(folder, units, *flags):
        folder.mkdir()
        jobs = [
            [*compiler, "-c", "-fvisibility=hidden", *flags, unit, "-o", folder / f"{index}-{Path(unit).stem}.o"]
            for index, unit in enumerate(units)
        ]
        with ThreadPoolExecutor(os.cpu_count()) as pool:
            list(pool.map(lambda job: subprocess.run(job, check=True, cwd=work, env=environment), jobs))
        return sorted(folder.glob("*.o"))

    tbb = compile_units(
        shared / "tbb", [root / name for name in tbb_units(root)],
        "-mrtm", "-mwaitpkg", "-DUSE_PTHREAD", "-D__TBB_BUILD", "-D__TBB_RESUMABLE_TASKS_USE_THREADS",
        "-D__TBB_DYNAMIC_LOAD_ENABLED=0", *(f"-I{root / 'vendor/tbb' / name}" for name in ("include", "src")),
    )
    counters = compile_units(
        shared / "metrics",
        [root / "vendor/prometheus-cpp/core" / name for name in re.findall(r"(?m)^\s*'([^']+\.cc)'", metrics)],
        f"-I{root / 'code/vendor/prometheus-cpp/include'}", f"-I{root / 'vendor/prometheus-cpp/core/include'}",
    )
    sources = sorted({name for names, _ in LINUX_HOSTS.values() for name in names})
    flags = [*(f"-D{flag}" for flag in defines), "-I.", *(f"-I../src/{name}" for name in INCLUDES)]
    units = compile_units(shared / "host", [PROJECT / "src/components" / name for name in sources], *flags)
    common = compile_units(shared / "common", UNITS, *flags)
    objects = {unit.name.split("-", 1)[1]: unit for unit in units}
    output.mkdir(parents=True, exist_ok=True)
    for name, (names, libraries) in LINUX_HOSTS.items():
        subprocess.run([
            *compiler, *(objects[Path(source).stem + ".o"] for source in names), *common, *tbb,
            *(counters if name == "license-host" else []), "-o", name, f"-L{artifact}",
            *(f"-l{library}" for library in libraries.split()), "-Wl,--allow-shlib-undefined", "-s",
        ], check=True, cwd=work, env=environment)
        shutil.move(work / name, output / name)


def main():
    parser = argparse.ArgumentParser(description="Build the optional Windows Cfx resource bridge")
    parser.add_argument("artifact", type=Path, help="Extracted original Windows component directory")
    parser.add_argument("--cache", type=Path, help="Private build cache outside the resource tree")
    parser.add_argument("--bridge-only", action="store_true", help="Skip the Rust release build")
    parser.add_argument("--linux-hosts", type=Path, help="Write the C# and license hosts for Linux to this folder")
    args = parser.parse_args()
    if args.linux_hosts:
        root = sources(args.cache.resolve())
        with tempfile.TemporaryDirectory(dir=root.parent) as scratch:
            compile_linux_hosts(args.artifact.resolve(strict=True), root, Path(scratch),
                                args.linux_hosts.resolve())
        return
    if sys.platform != "win32" or sys.maxsize < 2**32:
        parser.error("Use 64-bit Windows Python and the x86_64-pc-windows-msvc Rust target")
    os.environ.pop("CFX_BENCH_LICENSE_KEY", None)
    artifact = args.artifact.resolve(strict=True)
    build = check_artifact(artifact)
    cache = (args.cache or Path(os.environ["LOCALAPPDATA"]) / "FxServer-Rust/bridge").resolve()
    print(f"Preparing pinned Cfx headers for Windows {build}", flush=True)
    root = sources(cache)
    output = root.parent / f"escrow-{build}.dll"
    with tempfile.TemporaryDirectory(dir=root.parent) as scratch:
        compile_bridge(artifact, root, Path(scratch), output)
    print(f"Bridge compiled at {output}", flush=True)
    if not args.bridge_only:
        subprocess.run(["cargo", "build", "--release", "--locked"], cwd=PROJECT,
                       env={**os.environ, "CFX_ESCROW_BRIDGE": str(output)}, check=True)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Escrow build failed. {error}")
