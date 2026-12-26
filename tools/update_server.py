import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import urllib.request


REPO = "Opus67-User/FxServer-Rust"
NAME = "FXServer.exe"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def select(releases, beta):
    for release in releases:
        if release["draft"] or (release["prerelease"] and not beta):
            continue
        tag = release["tag_name"]
        if not re.fullmatch(r"v[0-9]+(?:\.[0-9]+){2}(?:-beta(?:\.[0-9]+)+)?", tag):
            continue
        for asset in release["assets"]:
            if asset["name"] != NAME:
                continue
            checksum = asset.get("digest") or ""
            if not re.fullmatch(r"sha256:[a-f0-9]{64}", checksum):
                raise ValueError(f"{tag} has no GitHub SHA-256 digest")
            return tag, checksum[7:]
    raise ValueError("No compatible release found. Use --beta to include beta releases.")


def open_https(url):
    response = urllib.request.urlopen(url, timeout=60)
    if not response.url.startswith("https://"):
        response.close()
        raise ValueError("Rejected an insecure redirect")
    return response


def replace(exe, source, expected):
    if not exe.is_file() or exe.is_symlink() or exe.parent.name.lower() in ("txruntime", "escrowruntime"):
        raise ValueError("Select the folder containing the top-level FXServer.exe")
    current = digest(exe)
    if current == expected:
        return False
    with tempfile.TemporaryDirectory(dir=exe.parent) as tmp:
        staged = Path(tmp) / NAME
        with staged.open("xb") as target:
            shutil.copyfileobj(source, target)
        if digest(staged) != expected:
            raise ValueError("SHA-256 mismatch, installed server left unchanged")
        backup = exe.parent / f"{NAME}.{current}.bak"
        if not backup.exists():
            copy = Path(tmp) / "backup"
            shutil.copyfile(exe, copy)
            os.link(copy, backup)
        if backup.is_symlink() or digest(backup) != current or digest(exe) != current:
            raise ValueError("Backup or installed file changed")
        os.replace(staged, exe)
        print(f"Rollback with --rollback {current}")
    return True


def main():
    parser = argparse.ArgumentParser(description="Maintain a stopped portable FxServer-Rust installation")
    parser.add_argument("folder", type=Path)
    parser.add_argument("--beta", action="store_true")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--apply", action="store_true")
    group.add_argument("--rollback")
    group.add_argument("--launch", action="store_true", help="Update before launching txAdmin")
    args = parser.parse_args()
    exe = args.folder.resolve(strict=True) / NAME
    if args.rollback:
        if not re.fullmatch("[a-f0-9]{64}", args.rollback):
            parser.error("Use a full backup SHA-256")
        with (exe.parent / f"{NAME}.{args.rollback}.bak").open("rb") as source:
            replace(exe, source, args.rollback)
        return
    with open_https(f"https://api.github.com/repos/{REPO}/releases") as response:
        tag, expected = select(json.load(response), args.beta)
    print(tag, expected)
    if not (args.apply or args.launch):
        return
    if digest(exe) != expected:
        with open_https(f"https://github.com/{REPO}/releases/download/{tag}/{NAME}") as source:
            replace(exe, source, expected)
    if args.launch:
        subprocess.run([exe], cwd=exe.parent, check=True)


if __name__ == "__main__":
    main()
