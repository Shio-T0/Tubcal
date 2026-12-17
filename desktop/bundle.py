"""Put Tubcal's desktop app together with a server of its own, for Windows, a Mac
(Apple Silicon) or Linux (x86-64).

The release workflow (.github/workflows/desktop.yml) runs it on each system. The
`mpv` and `stage` steps for Windows also run on Linux, for a cross-compiled test build
(`--os windows`).

    python desktop/bundle.py mpv BUILD/mpv [--os windows|macos]
        Windows: libmpv-2.dll, and mpv.lib to link the app against it
        macOS:   libmpv and the libraries it uses (media-kit's build), as dylibs
        (Linux's libmpv is built from source by linux/build.sh, in an old-glibc
        container, with the app)
        The app is then built with TUBCAL_MPV_LIB_DIR=BUILD/mpv (see build.rs).
    python desktop/bundle.py stage --exe APP --mpv BUILD/mpv --web frontend/dist \\
            --out BUILD/stage [--os ...]
        the folder that's installed: Velopack makes the installer (Windows), the .app
        and its .pkg (macOS) or the AppImage (Linux) from it
    python desktop/bundle.py check BUILD/stage          (on the system it's for)
        start that folder's server the way the app does, and ask it a few things;
        on Linux, also that the app runs on glibc 2.28 and wants nothing unusual

What the folder holds, beside the app:
    Tubcal.exe + libmpv-2.dll    Windows: the app, and mpv to play inside its window
    Tubcal + lib/*.dylib         macOS (Velopack puts the folder in Tubcal.app/Contents/MacOS)
    tubcal-desktop + lib/libmpv.so.2   Linux
    backend/                     the server: main.py, server/ (the core, the Screening
                                 Room and the Anime), the web pages (only for linking
                                 accounts), .env saying which rooms it has
    python/                      a Python of its own (python-build-standalone) with the
                                 server's packages, pinned and hashed by uv.lock; on
                                 macOS and Linux compiled ahead, as the app's folder
                                 can't be written to there
    bin/                         yt-dlp, and Node for yt-dlp's YouTube challenges
    LICENSE.txt, THIRD_PARTY_NOTICES.md

Everything downloaded is pinned below by its SHA-256. To move to a newer one, change
its URL and hash (each project publishes the hash beside the file).
"""

import argparse
import configparser
import hashlib
import json
import os
import re
import shutil
import socket
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
CACHE = REPO / "desktop" / "target" / "bundle-cache"

# The rooms the desktop app shows. Everything else of the server stays out.
ROOMS = ["youtube", "anime"]
PYTHON_VERSION = "3.13"
HERE = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
YTDLP_VERSION = "2026.12.06"

PINS = {
    "windows": {
        # shinchiro's builds are the ones mpv.io links to for Windows; plain x86-64,
        # so older processors play too (the -v3 build wants AVX2)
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
            f"https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/yt-dlp.exe",
            "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5",
        ),
    },
    "macos": {
        # media-kit's libmpv for macOS: mpv and FFmpeg built as LGPL dylibs (macOS 11+),
        # with the OpenGL render API the app draws through
        "mpv": (
            "https://github.com/media-kit/libmpv-darwin-build/releases/download/v0.7.3/"
            "libmpv-libs_v0.7.3_macos-arm64-video-full.tar.gz",
            "9bb168ec908b4801f4231f411e3278a0aea644a2b03ce375c880d2813ab7f949",
        ),
        "python": (
            "https://github.com/astral-sh/python-build-standalone/releases/download/20261211/"
            "cpython-3.13.18%2B20261211-aarch64-apple-darwin-install_only_stripped.tar.gz",
            "20f92cc152f5aa46ea47acace237833feb7c1b2a538e7845cca186aa69f99041",
        ),
        "node": (
            "https://nodejs.org/dist/v26.15.0/node-v26.15.0-darwin-arm64.tar.gz",
            "6de622de10ad1bd66a25d6d5d9cef09aafc9b9985a79e83dfa0d52f0c93be406",
        ),
        "yt-dlp": (
            f"https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/yt-dlp_macos",
            "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417",
        ),
    },
    "linux": {
        "python": (
            "https://github.com/astral-sh/python-build-standalone/releases/download/20261211/"
            "cpython-3.13.18%2B20261211-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz",
            "611aa9224aa2888f72cb561e68938a16fd6fdfef92a2bbdaee439adf54b61dca",
        ),
        "node": (
            "https://nodejs.org/dist/v26.15.0/node-v26.15.0-linux-x64.tar.xz",
            "8cca2e7a67e8e7d21ba7929638b18c5ad1c77a3229c1105b687dd1522b7c3fc6",
        ),
        "yt-dlp": (
            f"https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/yt-dlp_linux",
            "babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046",
        ),
    },
}

# What differs between the three folders.
TARGETS = {
    "windows": {
        "exe": "Tubcal.exe",
        "python": "python/python.exe",
        "site": "python/Lib/site-packages",
        "platform": "x86_64-pc-windows-msvc",
        "node": "node.exe",
        "yt-dlp": "yt-dlp.exe",
    },
    "macos": {
        "exe": "Tubcal",
        "python": "python/bin/python3",
        "site": f"python/lib/python{PYTHON_VERSION}/site-packages",
        "platform": "aarch64-apple-darwin",
        "node": "node",
        "yt-dlp": "yt-dlp",
    },
    "linux": {
        # winit names the window's class after the program: the menu entry's
        # StartupWMClass (src/appimage.rs)
        "exe": "tubcal-desktop",
        "python": "python/bin/python3",
        "site": f"python/lib/python{PYTHON_VERSION}/site-packages",
        # the oldest glibc the app and Node run on (linux/build.sh's container)
        "platform": "x86_64-manylinux_2_28",
        "node": "node",
        "yt-dlp": "yt-dlp",
    },
}

# Parts of Python the server never uses.
PYTHON_PRUNE = {
    "windows": [
        "tcl", "include", "libs", "Scripts",
        "Lib/tkinter", "Lib/idlelib", "Lib/turtledemo", "Lib/ensurepip", "Lib/test",
        "DLLs/_tkinter.pyd", "DLLs/tcl86t.dll", "DLLs/tk86t.dll",
    ],
    # globs; pip goes too, as the server's own upgrade of anipy is off in a sealed
    # app (TUBCAL_AUTO_UPDATE=0 from server.rs)
    "unix": [
        "include", "share", "lib/pkgconfig", "lib/itcl*", "lib/thread*", "lib/tcl*", "lib/tk*",
        "lib/libtcl*", "lib/libtk*",
        *(f"lib/python{PYTHON_VERSION}/{p}" for p in (
            "tkinter", "idlelib", "turtledemo", "ensurepip", "test", "lib2to3", "venv/scripts",
            "site-packages/pip", "site-packages/pip-*")),
    ],
}

# Linux: the libraries the app and its libmpv may ask the computer for. Every
# desktop distro has these (they're on the AppImage project's list of libraries
# not to bundle); anything else would have to come in the AppImage.
LINUX_SYSTEM_LIBS = {
    "libc.so.6", "libm.so.6", "libdl.so.2", "libpthread.so.0", "librt.so.1", "libgcc_s.so.1",
    "libstdc++.so.6", "ld-linux-x86-64.so.2", "libz.so.1", "libasound.so.2", "libpulse.so.0",
    "libfreetype.so.6", "libfribidi.so.0", "libharfbuzz.so.0", "libfontconfig.so.1",
    "libmpv.so.2",  # the AppImage's own, in lib/
}
LINUX_GLIBC = (2, 28)


def say(msg):
    print(f"bundle: {msg}", flush=True)


def fetch(os_name, name):
    """The pinned file, from the cache or the web, checked against its hash."""
    url, want = PINS[os_name][name]
    CACHE.mkdir(parents=True, exist_ok=True)
    path = CACHE / url.rsplit("/", 1)[1].replace("%2B", "+")
    if not path.is_file() or sha256(path) != want:
        say(f"downloading {name} for {os_name}")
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


def executable(path):
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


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


def mpv_windows(out):
    with tempfile.TemporaryDirectory() as tmp:
        run([sevenzip(), "x", "-y", f"-o{tmp}", fetch("windows", "mpv")], stdout=subprocess.DEVNULL)
        shutil.copy2(Path(tmp, "libmpv-2.dll"), out / "libmpv-2.dll")
    names = dll_exports(out / "libmpv-2.dll")
    if "mpv_create" not in names:
        sys.exit("bundle: libmpv-2.dll doesn't export mpv_create")
    (out / "mpv.def").write_text("LIBRARY libmpv-2.dll\nEXPORTS\n" + "".join(f"    {n}\n" for n in names))
    import_library(out / "mpv.def", out / "mpv.lib")
    say(f"mpv: {len(names)} exports, {out / 'mpv.lib'}")


def mpv_macos(out):
    # one folder of dylibs that name each other as @rpath/<name>, so they find
    # each other through the app's rpath (@executable_path/lib, build.rs)
    with tarfile.open(fetch("macos", "mpv")) as tar:
        for member in tar.getmembers():
            if member.isfile() and member.name.endswith(".dylib"):
                member.name = Path(member.name).name
                tar.extract(member, out, filter="data")
    if not (out / "libmpv.dylib").is_file():
        sys.exit("bundle: media-kit's archive has no libmpv.dylib")
    say(f"mpv: {', '.join(sorted(p.name for p in out.glob('*.dylib')))}")


def cmd_mpv(args):
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.os == "windows":
        mpv_windows(out)
    elif args.os == "macos":
        mpv_macos(out)
    else:
        sys.exit("bundle: Linux's libmpv is built by desktop/linux/build.sh")


def mpv_files(os_name, mpv_dir):
    """What of the mpv folder goes into the install, and where."""
    mpv_dir = Path(mpv_dir)
    if os_name == "windows":
        return [(mpv_dir / "libmpv-2.dll", "libmpv-2.dll")]
    if os_name == "macos":
        return [(p, f"lib/{p.name}") for p in sorted(mpv_dir.glob("*.dylib"))]
    return [(mpv_dir / "libmpv.so.2", "lib/libmpv.so.2")]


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


def copy_backend(dest, web, os_name):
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
        f"# Written by desktop/bundle.py: what Tubcal for {os_name} has.\n"
        f"TUBCAL_MODULES={','.join(ROOMS)}\n"
    )


def python_packages(site, os_name):
    """The server's packages for this system, exactly as uv.lock pins them."""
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
        run([uv, "pip", "install", "--quiet", "--target", site, "--python-platform", TARGETS[os_name]["platform"],
             "--python-version", PYTHON_VERSION, "--require-hashes", "-r", req])
    # launchers that point at the build machine's Python
    shutil.rmtree(site / "bin", ignore_errors=True)


def stage_python(out, os_name):
    with tarfile.open(fetch(os_name, "python")) as tar:
        tar.extractall(out, filter="data")  # one folder: python/
    py = out / "python"
    for p in PYTHON_PRUNE["windows" if os_name == "windows" else "unix"]:
        for target in py.glob(p):
            if target.is_dir() and not target.is_symlink():
                shutil.rmtree(target)
            else:
                target.unlink()
    if os_name == "windows":
        for test_pyd in (py / "DLLs").glob("_test*.pyd"):
            test_pyd.unlink()
    else:
        dynload = py / "lib" / f"python{PYTHON_VERSION}" / "lib-dynload"
        for test_so in [*dynload.glob("_test*"), *dynload.glob("_tkinter*"), *dynload.glob("xxlimited*")]:
            test_so.unlink()
        # scripts whose first line names the build machine's Python
        for script in (py / "bin").iterdir():
            if not script.name.startswith("python"):
                script.unlink()
        # the static library, for building C extensions against this Python
        for static in (py / "lib").glob(f"python{PYTHON_VERSION}/config-*"):
            shutil.rmtree(static)
    python_packages(out / TARGETS[os_name]["site"], os_name)


def stage_tools(out, os_name):
    t = TARGETS[os_name]
    bin_dir = out / "bin"
    bin_dir.mkdir()
    node = fetch(os_name, "node")
    if os_name == "windows":
        with zipfile.ZipFile(node) as z:
            top = z.namelist()[0].split("/")[0]
            for name, dest in ((f"{top}/node.exe", "node.exe"), (f"{top}/LICENSE", "node-LICENSE.txt")):
                with z.open(name) as src, open(bin_dir / dest, "wb") as dst:
                    shutil.copyfileobj(src, dst)
    else:
        with tarfile.open(node) as tar:
            top = tar.getnames()[0].split("/")[0]
            for name, dest in ((f"{top}/bin/node", "node"), (f"{top}/LICENSE", "node-LICENSE.txt")):
                with tar.extractfile(name) as src, open(bin_dir / dest, "wb") as dst:
                    shutil.copyfileobj(src, dst)
        executable(bin_dir / "node")
    shutil.copy2(fetch(os_name, "yt-dlp"), bin_dir / t["yt-dlp"])
    executable(bin_dir / t["yt-dlp"])
    # read by yt-dlp from its own folder; the app puts its folder first on the
    # server's PATH, then bin/, so this is the Node it finds
    (bin_dir / "yt-dlp.conf").write_text("# Solve YouTube's challenges with the Node beside Tubcal's yt-dlp.\n"
                                         "--js-runtimes node\n")
    # macOS and Linux: yt-dlp updates itself in a copy of its own (the program's
    # folder can't be written to); a release with a newer one than the copy has
    # reached replaces it (desktop/src/server.rs)
    (bin_dir / "yt-dlp.version").write_text(YTDLP_VERSION + "\n")


def compile_python(out, os_name):
    """macOS and Linux: every Python file compiled ahead, and checked by nothing but
    its hash, since the app's folder can't be written to (an AppImage) or mustn't
    be (a Mac app). Only on the system the folder is for: it runs its own Python."""
    if os_name == "windows":
        return
    if os_name != HERE:
        say("not compiling the Python files: that runs the folder's own Python, on its own system")
        return
    run([out / TARGETS[os_name]["python"], "-E", "-s", "-m", "compileall", "-q", "-f", "-j", "0",
         "--invalidation-mode", "unchecked-hash", out / "python" / "lib", out / "backend"])


def macho(path):
    with open(path, "rb") as f:
        return f.read(4) in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xce\xfa\xed\xfe")


def sign_macos(out):
    """Apple Silicon runs no code without a signature. What comes unsigned gets the
    ad-hoc kind ('-'), which is all an app outside Apple's developer programme has."""
    if HERE != "macos":
        say("not checking signatures: that's codesign, on a Mac")
        return
    signed = 0
    for path in sorted(out.rglob("*")):
        if path.is_symlink() or not path.is_file() or not macho(path):
            continue
        ok = subprocess.run(["codesign", "--verify", str(path)], capture_output=True).returncode == 0
        if not ok:
            run(["codesign", "--force", "--sign", "-", path])
            signed += 1
    say(f"signed {signed} files that had no signature")


def cmd_stage(args):
    os_name = args.os
    t = TARGETS[os_name]
    out = Path(args.out).resolve()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.copy2(args.exe, out / t["exe"])
    executable(out / t["exe"])
    for src, dest in mpv_files(os_name, args.mpv):
        (out / dest).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, out / dest)
    shutil.copy2(REPO / "LICENSE", out / "LICENSE.txt")
    shutil.copy2(REPO / "THIRD_PARTY_NOTICES.md", out / "THIRD_PARTY_NOTICES.md")

    say("python")
    stage_python(out, os_name)
    say("server")
    copy_backend(out / "backend", Path(args.web).resolve() if args.web else None, os_name)
    say("node, yt-dlp")
    stage_tools(out, os_name)
    compile_python(out, os_name)
    if os_name == "macos":
        sign_macos(out)

    size = sum(f.stat().st_size for f in out.rglob("*") if f.is_file() and not f.is_symlink())
    say(f"staged {out} for {os_name} ({size / 1e6:.0f} MB)")


# ── the check (on the system the folder is for) ───────────────────────────────


def get(port, path, timeout=10):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api{path}", timeout=timeout) as r:
        return json.load(r)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def elf_needs(path):
    """An ELF file's NEEDED libraries and the newest glibc version it asks for."""
    out = subprocess.run(["objdump", "-p", "-T", str(path)], capture_output=True, text=True, check=True).stdout
    needed = re.findall(r"^\s+NEEDED\s+(\S+)", out, re.M)
    versions = {tuple(int(n) for n in v.split(".")) for v in re.findall(r"GLIBC_(\d+(?:\.\d+)+)", out)}
    return needed, max(versions, default=(0,))


def check_linux_binaries(stage):
    """The app and its libmpv run on any distro with glibc 2.28 and ask the computer
    only for libraries every desktop has."""
    for path in (stage / TARGETS["linux"]["exe"], stage / "lib" / "libmpv.so.2"):
        needed, glibc = elf_needs(path)
        odd = sorted(set(needed) - LINUX_SYSTEM_LIBS)
        say(f"{path.name}: glibc {'.'.join(map(str, glibc))}, needs {', '.join(needed)}")
        if glibc > LINUX_GLIBC:
            sys.exit(f"bundle: {path.name} wants glibc {'.'.join(map(str, glibc))}, newer than "
                     f"{'.'.join(map(str, LINUX_GLIBC))}: build it with desktop/linux/build.sh")
        if odd:
            sys.exit(f"bundle: {path.name} wants {', '.join(odd)}, which not every distro has")
    exe = stage / TARGETS["linux"]["exe"]
    missing = [line for line in subprocess.run(["ldd", str(exe)], capture_output=True, text=True).stdout.splitlines()
               if "not found" in line]
    if missing:
        sys.exit("bundle: the app's libraries aren't all found:\n" + "\n".join(missing))
    if "libmpv.so.2 => " + str(stage / "lib") not in subprocess.run(["ldd", str(exe)], capture_output=True,
                                                                     text=True).stdout:
        sys.exit("bundle: the app doesn't take the libmpv beside it (its RUNPATH should be $ORIGIN/lib)")


def check_macos_binaries(stage):
    """The app finds its libmpv beside it, and nothing points into a build machine."""
    out = subprocess.run(["otool", "-L", str(stage / TARGETS["macos"]["exe"])], capture_output=True, text=True,
                         check=True).stdout
    say(out.strip())
    if "@rpath/libmpv.dylib" not in out:
        sys.exit("bundle: the app doesn't link @rpath/libmpv.dylib")
    for lib in (stage / "lib").glob("*.dylib"):
        deps = subprocess.run(["otool", "-L", str(lib)], capture_output=True, text=True, check=True).stdout
        for line in deps.splitlines()[1:]:
            dep = line.strip().split(" ")[0]
            if not dep.startswith(("@rpath/", "/usr/lib/", "/System/")):
                sys.exit(f"bundle: {lib.name} wants {dep}, which isn't on every Mac")
            if dep.startswith("@rpath/") and not (stage / "lib" / dep[len("@rpath/"):]).is_file():
                sys.exit(f"bundle: {lib.name} wants {dep}, which isn't in lib/")


def cmd_check(args):
    """Start the folder's server as desktop/src/server.rs does and ask it things."""
    stage = Path(args.stage).resolve()
    t = TARGETS[HERE]
    if HERE == "linux":
        check_linux_binaries(stage)
    elif HERE == "macos":
        check_macos_binaries(stage)
    python = stage / t["python"]
    bin_dir = stage / "bin"
    for exe in (bin_dir / t["node"], bin_dir / t["yt-dlp"]):
        run([exe, "--version"])
    flags = ["-X", "utf8", "-E", "-s"] + ([] if HERE == "windows" else ["-B"])
    run([python, *flags, "-c",
         "import anipy_api, flask, rapidfuzz, curl_cffi; "
         "from weeb_cli.providers.de.aniworld import AniWorldProvider; print('the anime scrapers import')"],
        cwd=stage / "backend")
    port = free_port()
    data = Path(tempfile.mkdtemp(prefix="tubcal-check-"))
    env = dict(os.environ, TUBCAL_PORT=str(port), TUBCAL_DATA_DIR=str(data), TUBCAL_AUTO_UPDATE="0",
               PATH=os.pathsep.join([str(bin_dir), os.environ.get("PATH", "")]))
    if HERE != "windows":
        env["TUBCAL_PARENT"] = str(os.getpid())
    log = open(data / "server.log", "w+")
    started = time.time()
    server = subprocess.Popen([str(python), *flags, "main.py"], cwd=stage / "backend",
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
    if HERE != "windows":
        # the app's folder is read-only in an AppImage and sealed in a Mac app
        written = [p for p in stage.rglob("*.pyc") if p.stat().st_mtime >= started]
        if written:
            sys.exit(f"bundle: the server wrote into its own folder: {written[0]} and {len(written) - 1} more")
        if not list((stage / "backend" / "server").glob("__pycache__/*.pyc")):
            sys.exit("bundle: the server's Python files weren't compiled ahead (stage on this system)")
    say("check passed")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("mpv")
    m.add_argument("out")
    m.add_argument("--os", choices=sorted(TARGETS), default=HERE)
    s = sub.add_parser("stage")
    s.add_argument("--exe", required=True)
    s.add_argument("--mpv", required=True)
    s.add_argument("--web")
    s.add_argument("--out", required=True)
    s.add_argument("--os", choices=sorted(TARGETS), default=HERE)
    c = sub.add_parser("check")
    c.add_argument("stage")
    args = ap.parse_args()
    {"mpv": cmd_mpv, "stage": cmd_stage, "check": cmd_check}[args.cmd](args)


if __name__ == "__main__":
    main()
