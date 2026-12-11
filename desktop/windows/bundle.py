"""Put Tubcal for Windows together: the desktop app with a server of its own.

The release workflow (.github/workflows/desktop-windows.yml) runs it on a Windows
machine; the first two steps also run on Linux, for a cross-compiled test build.

    python desktop/windows/bundle.py mpv BUILD/mpv
        libmpv-2.dll, and mpv.lib to link the app against it (TUBCAL_MPV_LIB_DIR)
    python desktop/windows/bundle.py stage --exe tubcal-desktop.exe --mpv BUILD/mpv \\
            --web frontend/dist --out BUILD/stage
        the folder the installer installs
    python desktop/windows/bundle.py check BUILD/stage          (on Windows)
        start that folder's server the way the app does, and ask it a few things

What the folder holds:
    Tubcal.exe, libmpv-2.dll     the app, and mpv to play inside its window
    backend\\                     the server: main.py, server\\ (the core, the Screening
                                 Room and the Anime), the web pages (only for linking
                                 accounts), .env saying which rooms it has
    python\\                      a Python of its own (python-build-standalone) with
                                 the server's packages, pinned and hashed by uv.lock
    bin\\                         yt-dlp, and Node for yt-dlp's YouTube challenges
    LICENSE.txt, THIRD_PARTY_NOTICES.md

Everything downloaded is pinned below by its SHA-256. To move to a newer one, change
its URL and hash (each project publishes the hash beside the file).
"""

import argparse
import configparser
import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
CACHE = REPO / "desktop" / "target" / "windows-cache"

# The rooms the desktop app shows. Everything else of the server stays out.
ROOMS = ["youtube", "anime"]
PYTHON_VERSION = "3.13"

PINS = {
    # shinchiro's builds are the ones mpv.io links to for Windows; plain x86-64, so
    # older processors play too (the -v3 build wants AVX2)
    "mpv": (
        "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/"
        "mpv-dev-x86_64-20261210-git-afd386480c.7z",
        "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5",
    ),
    "python": (
        "https://github.com/astral-sh/python-build-standalone/releases/download/20261211/"
        "cpython-3.13.18%2B20261211-x86_64-pc-windows-msvc-install_only_stripped.tar.gz",
        "4a00e4412e88a7fd2ca85331432f975f1da007e125b304a36c5b21a7a443bdfc",
    ),
    "node": (
        "https://nodejs.org/dist/v26.15.0/node-v26.15.0-win-x64.zip",
        "879421a4c4fc4c77a55c8e12ac1e1dadb3c4d4a52292d89d86a853468ba97f53",
    ),
    # updates itself (yt-dlp -U) once a day after install: see desktop/src/server.rs
    "yt-dlp": (
        "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp.exe",
        "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5",
    ),
}

# Parts of Python the server never uses.
PYTHON_PRUNE = [
    "tcl", "include", "libs", "Scripts",
    "Lib/tkinter", "Lib/idlelib", "Lib/turtledemo", "Lib/ensurepip", "Lib/test",
    "DLLs/_tkinter.pyd", "DLLs/tcl86t.dll", "DLLs/tk86t.dll",
]


def say(msg):
    print(f"bundle: {msg}", flush=True)


def fetch(name):
    """The pinned file, from the cache or the web, checked against its hash."""
    url, want = PINS[name]
    CACHE.mkdir(parents=True, exist_ok=True)
    path = CACHE / url.rsplit("/", 1)[1].replace("%2B", "+")
    if not path.is_file() or sha256(path) != want:
        say(f"downloading {name}")
        part = path.with_suffix(path.suffix + ".part")
        req = urllib.request.Request(url, headers={"User-Agent": "tubcal-bundle"})
        with urllib.request.urlopen(req, timeout=120) as r, open(part, "wb") as f:
            shutil.copyfileobj(r, f, 1 << 20)
        got = sha256(part)
        if got != want:
            part.unlink()
            sys.exit(f"bundle: {name} from {url} has SHA-256 {got}, not the pinned {want}")
        part.replace(path)
    return path


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def tool(*names, also=()):
    for n in names:
        found = shutil.which(n)
        if found:
            return found
    for p in also:
        if p and Path(p).is_file():
            return str(p)
    return None


def run(cmd, **kw):
    say("$ " + " ".join(str(c) for c in cmd))
    subprocess.run([str(c) for c in cmd], check=True, **kw)


# ── mpv ───────────────────────────────────────────────────────────────────────


def dll_exports(path):
    """The names a DLL exports, read from its PE export table."""
    data = Path(path).read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise ValueError(f"{path} isn't a PE file")
    coff = pe + 4
    sections_n, = struct.unpack_from("<H", data, coff + 2)
    opt_size, = struct.unpack_from("<H", data, coff + 16)
    opt = coff + 20
    magic, = struct.unpack_from("<H", data, opt)
    export_rva, _ = struct.unpack_from("<II", data, opt + (112 if magic == 0x20B else 96))
    sections = []
    for i in range(sections_n):
        vsize, va, rawsize, rawptr = struct.unpack_from("<IIII", data, opt + opt_size + i * 40 + 8)
        sections.append((va, max(vsize, rawsize), rawptr))

    def at(rva):
        for va, size, raw in sections:
            if va <= rva < va + size:
                return rva - va + raw
        raise ValueError(f"RVA {rva:#x} is in no section")

    table = at(export_rva)
    names_n, = struct.unpack_from("<I", data, table + 24)
    names_rva, = struct.unpack_from("<I", data, table + 32)
    names = []
    for i in range(names_n):
        rva, = struct.unpack_from("<I", data, at(names_rva) + 4 * i)
        start = at(rva)
        names.append(data[start:data.index(b"\0", start)].decode("ascii"))
    return names


def import_library(def_file, out):
    """mpv.lib from mpv.def, with whichever librarian is here."""
    dlltool = tool("llvm-dlltool", also=[r"C:\Program Files\LLVM\bin\llvm-dlltool.exe"])
    if dlltool:
        return run([dlltool, "-m", "i386:x86-64", "-d", def_file, "-l", out])
    lib = tool("llvm-lib", "lib", also=[r"C:\Program Files\LLVM\bin\llvm-lib.exe", msvc_lib()])
    if lib:
        return run([lib, f"/def:{def_file}", "/machine:x64", f"/out:{out}"])
    sys.exit("bundle: no llvm-dlltool, llvm-lib or MSVC lib.exe to make mpv.lib with")


def msvc_lib():
    vswhere = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"),
                   "Microsoft Visual Studio", "Installer", "vswhere.exe")
    if not vswhere.is_file():
        return None
    out = subprocess.run([str(vswhere), "-latest", "-products", "*", "-find", r"VC\Tools\MSVC\**\bin\Hostx64\x64\lib.exe"],
                         capture_output=True, text=True).stdout.split()
    return out[0] if out else None


def sevenzip():
    found = tool("7z", "7za", also=[r"C:\Program Files\7-Zip\7z.exe"])
    if not found:
        sys.exit("bundle: 7-Zip (7z) is needed to unpack mpv")
    return found


def cmd_mpv(args):
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        run([sevenzip(), "x", "-y", f"-o{tmp}", fetch("mpv")], stdout=subprocess.DEVNULL)
        shutil.copy2(Path(tmp, "libmpv-2.dll"), out / "libmpv-2.dll")
    names = dll_exports(out / "libmpv-2.dll")
    if "mpv_create" not in names:
        sys.exit("bundle: libmpv-2.dll doesn't export mpv_create")
    (out / "mpv.def").write_text("LIBRARY libmpv-2.dll\nEXPORTS\n" + "".join(f"    {n}\n" for n in names))
    import_library(out / "mpv.def", out / "mpv.lib")
    say(f"mpv: {len(names)} exports, {out / 'mpv.lib'}")


# ── the folder ────────────────────────────────────────────────────────────────


def manifest():
    cp = configparser.ConfigParser(interpolation=None)
    cp.read(REPO / "modules.ini", encoding="utf-8")
    return cp


def left_out_paths():
    """The server files of the rooms this install leaves out (modules.ini)."""
    cp = manifest()
    out = []
    for section in cp.sections():
        if section in ROOMS or section == "elsewhere":
            continue
        for p in cp.get(section, "paths", fallback="").split():
            if p.startswith("server/"):
                out.append(p)
    return out


def copy_backend(dest, web):
    dest.mkdir(parents=True)
    skip = left_out_paths()

    def left_out(rel):
        return any(rel == p.rstrip("/") or rel.startswith(p if p.endswith("/") else p + "/") for p in skip)

    for src in sorted((REPO / "server").rglob("*")):
        rel = src.relative_to(REPO).as_posix()
        if "__pycache__" in src.parts or left_out(rel) or not src.is_file():
            continue
        (dest / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dest / rel)
    for name in ("main.py", "modules.ini", "LICENSE", "THIRD_PARTY_NOTICES.md"):
        shutil.copy2(REPO / name, dest / name)
    if web:
        shutil.copytree(web, dest / "frontend" / "dist")
    # read by server/config.py (python-dotenv); the app sets the port and data folder
    (dest / ".env").write_text(
        "# Written by desktop/windows/bundle.py: what Tubcal for Windows has.\n"
        f"TUBCAL_MODULES={','.join(ROOMS)}\n"
    )


def python_packages(site):
    """The server's packages for Windows, exactly as uv.lock pins them."""
    uv = tool("uv")
    if not uv:
        sys.exit("bundle: uv is needed to install the server's packages")
    groups = []
    cp = manifest()
    for room in ROOMS:
        groups += cp.get(room, "groups", fallback="").split()
        if cp.get(room, "extras", fallback="").split():
            sys.exit(f"bundle: {room} wants pyproject extras; add them to the export below")
    with tempfile.TemporaryDirectory() as tmp:
        req = Path(tmp, "requirements.txt")
        run([uv, "export", "--frozen", "--no-dev", "--no-default-groups", *[a for g in groups for a in ("--group", g)],
             "--no-emit-project", "--format", "requirements-txt", "-o", req], cwd=REPO, stdout=subprocess.DEVNULL)
        run([uv, "pip", "install", "--quiet", "--target", site, "--python-platform", "x86_64-pc-windows-msvc",
             "--python-version", PYTHON_VERSION, "--require-hashes", "-r", req])
    # launchers that point at the build machine's Python
    shutil.rmtree(site / "bin", ignore_errors=True)


def cmd_stage(args):
    out = Path(args.out).resolve()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.copy2(args.exe, out / "Tubcal.exe")
    shutil.copy2(Path(args.mpv, "libmpv-2.dll"), out / "libmpv-2.dll")
    shutil.copy2(REPO / "LICENSE", out / "LICENSE.txt")
    shutil.copy2(REPO / "THIRD_PARTY_NOTICES.md", out / "THIRD_PARTY_NOTICES.md")

    say("python")
    with tarfile.open(fetch("python")) as tar:
        tar.extractall(out, filter="data")  # one folder: python/
    for p in PYTHON_PRUNE:
        target = out / "python" / p
        if target.is_dir():
            shutil.rmtree(target)
        elif target.is_file():
            target.unlink()
    for test_pyd in (out / "python" / "DLLs").glob("_test*.pyd"):
        test_pyd.unlink()
    python_packages(out / "python" / "Lib" / "site-packages")

    say("server")
    copy_backend(out / "backend", Path(args.web).resolve() if args.web else None)

    say("node, yt-dlp")
    bin_dir = out / "bin"
    bin_dir.mkdir()
    with zipfile.ZipFile(fetch("node")) as z:
        top = z.namelist()[0].split("/")[0]
        for name, dest in ((f"{top}/node.exe", "node.exe"), (f"{top}/LICENSE", "node-LICENSE.txt")):
            with z.open(name) as src, open(bin_dir / dest, "wb") as dst:
                shutil.copyfileobj(src, dst)
    shutil.copy2(fetch("yt-dlp"), bin_dir / "yt-dlp.exe")
    # read by yt-dlp.exe from its own folder; the app puts bin\ first on the
    # server's PATH, so this is the Node it finds
    (bin_dir / "yt-dlp.conf").write_text("# Solve YouTube's challenges with the Node beside this file.\n"
                                         "--js-runtimes node\n")

    size = sum(f.stat().st_size for f in out.rglob("*") if f.is_file())
    say(f"staged {out} ({size / 1e6:.0f} MB)")


# ── the check (on Windows) ────────────────────────────────────────────────────


def get(port, path, timeout=10):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api{path}", timeout=timeout) as r:
        return json.load(r)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def cmd_check(args):
    """Start the folder's server as desktop/src/server.rs does and ask it things."""
    stage = Path(args.stage).resolve()
    python = stage / "python" / "python.exe"
    bin_dir = stage / "bin"
    for exe, flag in ((bin_dir / "node.exe", "--version"), (bin_dir / "yt-dlp.exe", "--version")):
        run([exe, flag])
    run([python, "-X", "utf8", "-E", "-s", "-c",
         "import anipy_api, flask, rapidfuzz, curl_cffi; "
         "from weeb_cli.providers.de.aniworld import AniWorldProvider; print('the anime scrapers import')"],
        cwd=stage / "backend")
    port = free_port()
    data = Path(tempfile.mkdtemp(prefix="tubcal-check-"))
    env = dict(os.environ, TUBCAL_PORT=str(port), TUBCAL_DATA_DIR=str(data), TUBCAL_AUTO_UPDATE="0",
               PATH=os.pathsep.join([str(bin_dir), os.environ.get("PATH", "")]))
    log = open(data / "server.log", "w+")
    server = subprocess.Popen([str(python), "-X", "utf8", "-E", "-s", "main.py"], cwd=stage / "backend",
                              env=env, stdout=log, stderr=subprocess.STDOUT,
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    try:
        health = None
        for _ in range(150):
            if server.poll() is not None:
                break
            try:
                health = get(port, "/health", timeout=2)
                break
            except OSError:
                time.sleep(0.4)
        if not health or not health.get("ok"):
            log.seek(0)
            sys.exit("bundle: the server didn't answer. Its log:\n" + log.read())
        modules = sorted(health["data"]["modules"])
        say(f"health: {health['data']}")
        if modules != sorted(ROOMS):
            sys.exit(f"bundle: the server has {modules}, not {sorted(ROOMS)}")
        if not (data / "tubcal.db").is_file():
            sys.exit("bundle: the database isn't in TUBCAL_DATA_DIR")
        # a real YouTube resolve: yt-dlp, with Node for the challenges. Datacentre
        # addresses are sometimes asked to sign in, so this one only warns.
        try:
            streams = get(port, "/youtube/stream/jNQXAC9IVRw", timeout=90)
            ok = streams.get("ok") and streams["data"].get("streams")
            say(f"youtube: {'resolved' if ok else 'not resolved: ' + str(streams.get('error'))[:300]}")
        except OSError as e:
            say(f"youtube: not resolved ({e})")
    finally:
        server.kill()
        server.wait()
        log.close()
        shutil.rmtree(data, ignore_errors=True)
    say("check passed")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("mpv")
    m.add_argument("out")
    s = sub.add_parser("stage")
    s.add_argument("--exe", required=True)
    s.add_argument("--mpv", required=True)
    s.add_argument("--web")
    s.add_argument("--out", required=True)
    c = sub.add_parser("check")
    c.add_argument("stage")
    args = ap.parse_args()
    {"mpv": cmd_mpv, "stage": cmd_stage, "check": cmd_check}[args.cmd](args)


if __name__ == "__main__":
    main()
