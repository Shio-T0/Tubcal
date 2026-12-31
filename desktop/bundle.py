"""Put a Tubcal release together from a finished build.

A release is a small core, which the installers carry, and a zip for each part a
module is made of, which Tubcal downloads when someone picks that module
(desktop/core/src/modules.rs):

    bundle.py mpv DIR      get libmpv for Windows or macOS
    bundle.py speech DIR   get what the Assistant hears and speaks with
    bundle.py webrtc DIR   get the WebRTC that Calls is built with
    bundle.py stage ...    OUT/core    what the installer puts on a computer
                           OUT/parts   Tubcal-<version>-<system>-<part>.zip, and
                                       the list of them with sizes and SHA-256
    bundle.py check OUT    start the staged program on the system it's for, with
                           no modules, with one, and with all of them

Python is a build tool only.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
CACHE = REPO / "desktop" / "target" / "bundle-cache"
RELEASES = "https://github.com/Shio-T0/Tubcal/releases/download"

HERE = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
YTDLP_VERSION = "2026.12.06"
# what the Assistant hears and speaks with. Its `sys.rs` holds the shapes of this
# version's C API: a newer one means looking those up again
SHERPA_VERSION = "2.0.4"
# LiveKit's build of WebRTC, linked into Calls: the one `webrtc-sys-build` in Cargo.lock
# names (WEBRTC_TAG in its src/lib.rs), which would fetch it without a checksum
WEBRTC = "https://github.com/livekit/rust-sdks/releases/download/webrtc-a6e4448/webrtc-{}-release.zip"

PINS = {
    "windows": {
        # shinchiro's builds are the ones mpv.io links to for Windows; plain x86-64,
        # so older processors play too (the -v3 build wants AVX2)
        "mpv": (
            "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/"
            "mpv-dev-x86_64-20261210-git-afd386480c.7z",
            "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5",
        ),
        "node": (
            "https://nodejs.org/dist/v26.15.0/node-v26.15.0-win-x64.zip",
            "879421a4c4fc4c77a55c8e12ac1e1dadb3c4d4a52292d89d86a853468ba97f53",
        ),
        "yt-dlp": (
            f"https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/yt-dlp.exe",
            "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5",
        ),
        "webrtc": (WEBRTC.format("win-x64"), "464c2aff2ff84f78e08c205a21cff82ef093a2532cf0bd800bb34347a0f0360c"),
        "speech": (
            f"https://github.com/k2-fsa/sherpa-onnx/releases/download/v{SHERPA_VERSION}/"
            f"sherpa-onnx-v{SHERPA_VERSION}-win-x64-shared-MT-Release-lib.tar.bz2",
            "895a0160132486804490370626028fc97eac9c2fa3fcf6284b838ebbe4d15050",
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
        "node": (
            "https://nodejs.org/dist/v26.15.0/node-v26.15.0-darwin-arm64.tar.gz",
            "6de622de10ad1bd66a25d6d5d9cef09aafc9b9985a79e83dfa0d52f0c93be406",
        ),
        "yt-dlp": (
            f"https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/yt-dlp_macos",
            "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417",
        ),
        "webrtc": (WEBRTC.format("mac-arm64"), "60a360bf5789ba95d3291b5f6686c4356cf64592f4bd41373ee59c6f45044546"),
        "speech": (
            f"https://github.com/k2-fsa/sherpa-onnx/releases/download/v{SHERPA_VERSION}/"
            f"sherpa-onnx-v{SHERPA_VERSION}-osx-arm64-shared-lib.tar.bz2",
            "9a4eed2cc5315d1de1edd5bba8c826605f1c2e319410c50c900f1b5df172751c",
        ),
    },
    "linux": {
        "node": (
            "https://nodejs.org/dist/v26.15.0/node-v26.15.0-linux-x64.tar.xz",
            "8cca2e7a67e8e7d21ba7929638b18c5ad1c77a3229c1105b687dd1522b7c3fc6",
        ),
        "yt-dlp": (
            f"https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/yt-dlp_linux",
            "babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046",
        ),
        "webrtc": (WEBRTC.format("linux-x64"), "f132b5744dc5b3d0a4a5cf5e06b8331a0a71fc955e73901cacb9f0ca027031fa"),
        "speech": (
            f"https://github.com/k2-fsa/sherpa-onnx/releases/download/v{SHERPA_VERSION}/"
            f"sherpa-onnx-v{SHERPA_VERSION}-linux-x64-shared-lib.tar.bz2",
            "aa6c181dc00285bb56ad0c9d7dcce77e536d44e265f96cb87da29cc8761ab242",
        ),
    },
}

# What differs between the three systems. `system` names it in file names, as
# Velopack's channels do.
TARGETS = {
    "windows": {
        "system": "win-x64",
        "built": "tubcal-desktop.exe",
        "exe": "Tubcal.exe",
        "library": "{}.dll",
        "std": "std-*.dll",
        "node": "node.exe",
        "yt-dlp": "yt-dlp.exe",
    },
    "macos": {
        "system": "osx-arm64",
        "built": "tubcal-desktop",
        "exe": "Tubcal",
        "library": "lib{}.dylib",
        "std": "libstd-*.dylib",
        "node": "node",
        "yt-dlp": "yt-dlp",
    },
    "linux": {
        # winit names the window's class after the program: the menu entry's
        # StartupWMClass (core/src/appimage.rs)
        "system": "linux-x64",
        "built": "tubcal-desktop",
        "exe": "tubcal-desktop",
        "library": "lib{}.so",
        "std": "libstd-*.so",
        "node": "node",
        "yt-dlp": "yt-dlp",
    },
}

# The parts that are libraries of ours: a folder each in desktop/modules.
LIBRARIES = sorted(p.parent.name for p in (REPO / "desktop" / "modules").glob("*/Cargo.toml"))

# Linux: the libraries Tubcal and its libmpv may ask the computer for. Every
# desktop distro has these (they're on the AppImage project's list of libraries
# not to bundle); anything else would have to come with Tubcal.
LINUX_SYSTEM_LIBS = {
    "libc.so.6", "libm.so.6", "libdl.so.2", "libpthread.so.0", "librt.so.1", "libgcc_s.so.1",
    "libstdc++.so.6", "ld-linux-x86-64.so.2", "libz.so.1", "libasound.so.2", "libpulse.so.0",
    "libfreetype.so.6", "libfribidi.so.0", "libharfbuzz.so.0", "libfontconfig.so.1",
    # Calls, to ask the desktop which screen or window to share
    "libglib-2.0.so.0", "libgobject-2.0.so.0", "libgio-2.0.so.0",
}
LINUX_GLIBC = (2, 28)

# Windows: what isn't part of Windows and comes with the core.
WINDOWS_RUNTIME = {"vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"}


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


def version():
    text = (REPO / "desktop" / "Cargo.toml").read_text(encoding="utf-8")
    return re.search(r'^version = "([^"]+)"', text, re.M)[1]


# ── mpv ───────────────────────────────────────────────────────────────────────


def sevenzip():
    found = tool("7z", "7za", also=[r"C:\Program Files\7-Zip\7z.exe"])
    if not found:
        sys.exit("bundle: 7-Zip (7z) is needed to unpack mpv")
    return found


# ── speech ────────────────────────────────────────────────────────────────────

SPEECH = {
    "windows": ("onnxruntime.dll", "sherpa-onnx-c-api.dll"),
    "macos": ("libonnxruntime.dylib", "libsherpa-onnx-c-api.dylib"),
    "linux": ("libonnxruntime.so", "libsherpa-onnx-c-api.so"),
}


def speech(out, os_name):
    """sherpa-onnx and the ONNX Runtime it stands on, out of its release: each finds
    the other in its own folder."""
    left = set(SPEECH[os_name])
    with tarfile.open(fetch(os_name, "speech")) as tar:
        for member in tar:
            name = member.name.rsplit("/", 1)[-1]
            if member.isfile() and name in left:
                with tar.extractfile(member) as src, open(out / name, "wb") as dst:
                    shutil.copyfileobj(src, dst)
                executable(out / name)
                left.remove(name)
    if left:
        sys.exit(f"bundle: {', '.join(sorted(left))} isn't in sherpa-onnx's archive")


def cmd_speech(args):
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    speech(out, args.os)
    say(f"{', '.join(SPEECH[args.os])} in {out}")


# ── webrtc ────────────────────────────────────────────────────────────────────


def cmd_webrtc(args):
    """The build of Calls takes it from here when LK_CUSTOM_WEBRTC names the folder."""
    out = Path(args.out).resolve()
    stamp = out / ".from"
    pin = PINS[args.os]["webrtc"][1]
    if stamp.is_file() and stamp.read_text() == pin:
        return say(f"webrtc is in {out}")
    if out.exists() and any(out.iterdir()) and not stamp.is_file():
        sys.exit(f"bundle: {out} has something else in it")
    path = fetch(args.os, "webrtc")
    shutil.rmtree(out, ignore_errors=True)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp, zipfile.ZipFile(path) as z:
        z.extractall(tmp)
        # one folder, named after the system
        inside, = Path(tmp).iterdir()
        inside.rename(out)
    stamp.write_text(pin)
    say(f"webrtc: {out}")


# ── mpv, unpacked ─────────────────────────────────────────────────────────────


def cmd_mpv(args):
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.os == "windows":
        run([sevenzip(), "e", "-y", f"-o{out}", fetch("windows", "mpv"), "libmpv-2.dll"], stdout=subprocess.DEVNULL)
        found = [out / "libmpv-2.dll"]
    elif args.os == "macos":
        # one folder of dylibs that name each other as @rpath/<name>
        with tarfile.open(fetch("macos", "mpv")) as tar:
            for member in tar.getmembers():
                if member.isfile() and member.name.endswith(".dylib"):
                    member.name = Path(member.name).name
                    tar.extract(member, out, filter="data")
        found = [out / "libmpv.dylib", *sorted(out.glob("*.dylib"))]
    else:
        sys.exit("bundle: Linux's libmpv is built by desktop/linux/build.sh")
    if not found[0].is_file():
        sys.exit(f"bundle: there's no {found[0].name} in what came")
    say(f"mpv: {', '.join(sorted({p.name for p in found}))}")


def mpv_files(os_name, mpv_dir):
    mpv_dir = Path(mpv_dir)
    if os_name == "macos":
        return sorted(mpv_dir.glob("*.dylib"))
    return [mpv_dir / ("libmpv-2.dll" if os_name == "windows" else "libmpv.so.2")]


# ── making files smaller, and sure of their neighbours ────────────────────────


def pe_sections(data):
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise ValueError("not a PE file")
    count, = struct.unpack_from("<H", data, pe + 6)
    opt_size, = struct.unpack_from("<H", data, pe + 20)
    opt = pe + 24
    for i in range(count):
        at = opt + opt_size + i * 40
        name = bytes(data[at:at + 8]).rstrip(b"\0").decode("ascii", "replace")
        vsize, va, rawsize, raw = struct.unpack_from("<IIII", data, at + 8)
        yield name, va, vsize, raw, rawsize


def pe_needs(path):
    """The DLLs a PE file asks for, in lower case."""
    data = Path(path).read_bytes()
    opt = struct.unpack_from("<I", data, 0x3C)[0] + 24
    imports, = struct.unpack_from("<I", data, opt + 112 + 8)
    sections = list(pe_sections(data))

    def at(rva):
        for _, va, vsize, raw, rawsize in sections:
            if va <= rva < va + max(vsize, rawsize):
                return rva - va + raw
        raise ValueError(f"RVA {rva:#x} is in no section")

    needs, entry = set(), at(imports) if imports else None
    while entry is not None:
        name, = struct.unpack_from("<I", data, entry + 12)
        if not name:
            break
        start = at(name)
        needs.add(data[start:data.index(b"\0", start)].decode("ascii").lower())
        entry += 20
    return needs


def macho_sections(data):
    """The sections of a 64-bit little-endian Mach-O file: name, offset, size."""
    if data[:4] != b"\xcf\xfa\xed\xfe":
        raise ValueError("not a 64-bit Mach-O file")
    count, = struct.unpack_from("<I", data, 16)
    at = 32
    for _ in range(count):
        cmd, size = struct.unpack_from("<II", data, at)
        if cmd == 0x19:  # LC_SEGMENT_64
            n, = struct.unpack_from("<I", data, at + 64)
            for i in range(n):
                s = at + 72 + i * 80
                name = bytes(data[s:s + 16]).rstrip(b"\0").decode("ascii", "replace")
                length, offset = struct.unpack_from("<QI", data, s + 40)
                yield name, offset, length
        at += size


def slim(path, os_name):
    """A Rust library also holds what a compiler needs to build against it
    (.rustc), tens of megabytes nothing reads when Tubcal runs. Linux's strip
    takes it out, and so does `cut_section` on Windows; on macOS it's blanked,
    which packs to nothing."""
    if os_name == "linux":
        run(["strip", "--strip-all", "--remove-section=.rustc", path])
        return
    if os_name == "macos" and HERE == "macos":
        run(["strip", "-x", path], stderr=subprocess.DEVNULL)
    data = bytearray(path.read_bytes())
    if os_name == "windows":
        cut_section(data, ".rustc")
    else:
        for name, offset, size in macho_sections(data):
            if name == ".rustc":
                data[offset:offset + size] = bytes(size)
    path.write_bytes(data)


def cut_section(data, wanted):
    """Take a section's bytes out of a Windows library. The section stays in the
    list with nothing in the file, as one for uninitialised data has, so every
    other address in the library holds."""
    pe, = struct.unpack_from("<I", data, 0x3C)
    count, = struct.unpack_from("<H", data, pe + 6)
    table = pe + 24 + struct.unpack_from("<H", data, pe + 20)[0]
    headers = [table + i * 40 for i in range(count)]
    for h in headers:
        size, start = struct.unpack_from("<II", data, h + 16)
        if bytes(data[h:h + 8]).rstrip(b"\0").decode("ascii", "replace") != wanted or not size:
            continue
        del data[start:start + size]
        struct.pack_into("<II", data, h + 16, 0, 0)
        for other in headers:
            at, = struct.unpack_from("<I", data, other + 20)
            if at > start:
                struct.pack_into("<I", data, other + 20, at - size)


def macho(path):
    with open(path, "rb") as f:
        return f.read(4) in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xce\xfa\xed\xfe")


def macho_needs(path):
    out = subprocess.run(["otool", "-L", str(path)], capture_output=True, text=True, check=True).stdout
    # a heading for each processor the file is for, and its libraries indented under it
    return sorted({line.strip().split(" ")[0] for line in out.splitlines() if line.startswith("\t")})


def settle_macos(path, own_folder=False):
    """Our libraries ask for each other by @rpath, never by where the build machine
    had them, and carry a signature: Apple Silicon runs no code without one. The
    ad-hoc kind ('-') is all an app outside Apple's developer programme has."""
    if HERE != "macos":
        say(f"{path.name}: not relinked or signed; that takes a Mac")
        return
    ours = re.compile(r"(libtubcal_core|libstd-[0-9a-f]+)\.dylib$")
    changes = []
    if path.suffix == ".dylib" and not own_folder:
        changes += ["-id", f"@rpath/{path.name}"]
    for dep in macho_needs(path):
        name = dep.rsplit("/", 1)[-1]
        if ours.match(name) and dep != f"@rpath/{name}":
            changes += ["-change", dep, f"@rpath/{name}"]
    if own_folder:
        # libmpv's neighbours are in its own folder
        changes += ["-add_rpath", "@loader_path"]
    if changes:
        run(["install_name_tool", *changes, path], stderr=subprocess.DEVNULL)
    run(["codesign", "--force", "--sign", "-", path], stderr=subprocess.DEVNULL)


def windows_runtime(needed):
    """Microsoft's C runtime, which its licence lets a program bring along."""
    if not needed:
        return []
    folders = []
    if HERE == "windows":
        vswhere = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"),
                       "Microsoft Visual Studio", "Installer", "vswhere.exe")
        if vswhere.is_file():
            out = subprocess.run([str(vswhere), "-latest", "-products", "*", "-find",
                                  r"VC\Redist\MSVC\**\x64\Microsoft.VC*.CRT\vcruntime140.dll"],
                                 capture_output=True, text=True).stdout.splitlines()
            folders += [Path(line).parent for line in reversed(out) if "debug" not in line.lower()]
        folders.append(Path(os.environ.get("SystemRoot", r"C:\Windows"), "System32"))
    for folder in folders:
        if all((folder / name).is_file() for name in needed):
            return [folder / name for name in sorted(needed)]
    if HERE == "windows":
        sys.exit(f"bundle: {', '.join(sorted(needed))} not found on this computer")
    say(f"left out {', '.join(sorted(needed))}: that takes Windows")
    return []


# ── the release ───────────────────────────────────────────────────────────────


RUST_TARGETS = {
    "windows": "x86_64-pc-windows-msvc",
    "macos": "aarch64-apple-darwin",
    "linux": "x86_64-unknown-linux-gnu",
}


def rust_std(os_name, folder):
    """The build's copy of Rust's standard library, which the core and the modules share."""
    if folder is None:
        folder = subprocess.run(["rustc", "--print", "target-libdir", "--target", RUST_TARGETS[os_name]],
                                capture_output=True, text=True, check=True).stdout.strip()
    found = sorted(Path(folder).glob(TARGETS[os_name]["std"]))
    if len(found) != 1:
        sys.exit(f"bundle: {len(found)} copies of Rust's standard library in {folder}")
    return found[0]


def pack(folder, zip_path):
    """The folder as a zip that comes out the same for the same files."""
    unpacked = 0
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for path in sorted(p for p in folder.rglob("*") if p.is_file()):
            info = zipfile.ZipInfo(path.relative_to(folder).as_posix(), (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (0o100755 if path.stat().st_mode & 0o111 else 0o100644) << 16
            with path.open("rb") as src, z.open(info, "w") as dst:
                shutil.copyfileobj(src, dst, 1 << 20)
            unpacked += path.stat().st_size
    return unpacked


def youtube_tools(out, os_name):
    """yt-dlp, and the Node.js it solves YouTube's player challenges with."""
    t = TARGETS[os_name]
    node = fetch(os_name, "node")
    wanted = {"node.exe" if os_name == "windows" else "bin/node": t["node"], "LICENSE": "node-LICENSE.txt"}
    if os_name == "windows":
        with zipfile.ZipFile(node) as z:
            top = z.namelist()[0].split("/")[0]
            for name, dest in wanted.items():
                with z.open(f"{top}/{name}") as src, open(out / dest, "wb") as dst:
                    shutil.copyfileobj(src, dst)
    else:
        with tarfile.open(node) as tar:
            top = tar.getnames()[0].split("/")[0]
            for name, dest in wanted.items():
                with tar.extractfile(f"{top}/{name}") as src, open(out / dest, "wb") as dst:
                    shutil.copyfileobj(src, dst)
    shutil.copyfile(fetch(os_name, "yt-dlp"), out / t["yt-dlp"])
    for name in (t["node"], t["yt-dlp"]):
        executable(out / name)


def cmd_stage(args):
    os_name = args.os
    t = TARGETS[os_name]
    build, out = Path(args.build).resolve(), Path(args.out).resolve()
    if out.exists():
        shutil.rmtree(out)
    core, parts = out / "core", out / "parts"
    core.mkdir(parents=True)
    parts.mkdir()

    def library(name):
        return build / t["library"].format(f"tubcal_{name}")

    for src, dest in ((build / t["built"], t["exe"]), (library("core"), library("core").name)):
        shutil.copyfile(src, core / dest)
        slim(core / dest, os_name)
        executable(core / dest)
    std = rust_std(os_name, args.std)
    shutil.copyfile(std, core / std.name)
    executable(core / std.name)
    if os_name == "macos":
        for path in sorted(core.iterdir()):
            settle_macos(path)
    shutil.copyfile(REPO / "LICENSE", core / "LICENSE.txt")
    shutil.copyfile(REPO / "THIRD_PARTY_NOTICES.md", core / "THIRD_PARTY_NOTICES.md")

    name = f"Tubcal-{version()}-{t['system']}"
    listed = {}
    runtime = set()
    if os_name == "windows":
        runtime |= set().union(*(pe_needs(p) for p in core.iterdir() if p.suffix in (".exe", ".dll")))
    with tempfile.TemporaryDirectory() as tmp:
        for part in [*LIBRARIES, "mpv", "youtube-tools", "speech"]:
            folder = Path(tmp, part)
            folder.mkdir()
            if part == "mpv":
                for src in mpv_files(os_name, args.mpv):
                    shutil.copyfile(src, folder / src.name)
                    executable(folder / src.name)
                    if os_name == "macos":
                        settle_macos(folder / src.name, own_folder=True)
            elif part == "youtube-tools":
                youtube_tools(folder, os_name)
                if os_name == "macos":
                    for path in (folder / t["node"], folder / t["yt-dlp"]):
                        if HERE == "macos" and subprocess.run(["codesign", "--verify", str(path)],
                                                              capture_output=True).returncode:
                            run(["codesign", "--force", "--sign", "-", path])
            elif part == "speech":
                speech(folder, os_name)
                if HERE == "macos":
                    for path in sorted(folder.iterdir()):
                        if subprocess.run(["codesign", "--verify", str(path)], capture_output=True).returncode:
                            run(["codesign", "--force", "--sign", "-", path])
            else:
                src = library(part)
                shutil.copyfile(src, folder / src.name)
                slim(folder / src.name, os_name)
                executable(folder / src.name)
                if os_name == "macos":
                    settle_macos(folder / src.name)
                elif os_name == "windows":
                    runtime |= pe_needs(folder / src.name)
                if part == "calls":
                    # the licences of what's linked into it, in full, as they ask
                    with zipfile.ZipFile(fetch(os_name, "webrtc")) as z:
                        text, = (n for n in z.namelist() if n.endswith("-release/LICENSE.md"))
                        (folder / "WEBRTC-LICENSES.md").write_bytes(z.read(text))
            file = parts / f"{name}-{part}.zip"
            unpacked = pack(folder, file)
            listed[part] = {"file": file.name, "sha256": sha256(file), "size": file.stat().st_size, "unpacked": unpacked}
            say(f"{part}: {file.stat().st_size / 1e6:.1f} MB, {unpacked / 1e6:.1f} MB unpacked")
    for src in windows_runtime(runtime & WINDOWS_RUNTIME):
        shutil.copyfile(src, core / src.name)

    source = args.source or f"{RELEASES}/desktop-v{version()}"
    text = json.dumps({"version": version(), "system": t["system"], "from": source, "parts": listed}, indent=1) + "\n"
    # beside the program, for what it downloads; and in the release, for the
    # version before this one, which gets the new parts before it updates
    (core / "modules.json").write_text(text, encoding="utf-8", newline="\n")
    (parts / f"{name}-modules.json").write_text(text, encoding="utf-8", newline="\n")
    size = sum(f.stat().st_size for f in core.rglob("*") if f.is_file())
    say(f"staged {out} for {os_name}: a core of {size / 1e6:.0f} MB and {len(listed)} parts")


# ── the check (on the system the release is for) ──────────────────────────────


def elf_needs(path):
    """An ELF file's NEEDED libraries and the newest glibc version it asks for."""
    out = subprocess.run(["objdump", "-p", "-T", str(path)], capture_output=True, text=True, check=True).stdout
    needed = re.findall(r"^\s+NEEDED\s+(\S+)", out, re.M)
    versions = {tuple(int(n) for n in v.split(".")) for v in re.findall(r"GLIBC_(\d+(?:\.\d+)+)", out)}
    return needed, max(versions, default=(0,))


def check_binaries(core, store):
    """Every library Tubcal asks for is its own or one each of these systems has,
    and nothing points into the machine that built it."""
    own = {p.name for p in core.iterdir()}
    for path in sorted([*core.iterdir(), *(p for p in store.rglob("*") if p.is_file())]):
        near = own | {p.name for p in path.parent.iterdir()}
        if HERE == "linux":
            if path.read_bytes()[:4] != b"\x7fELF" or path.name in ("node", "yt-dlp"):
                continue
            needs, glibc = elf_needs(path)
            if glibc > LINUX_GLIBC:
                sys.exit(f"bundle: {path.name} wants glibc {'.'.join(map(str, glibc))}, newer than "
                         f"{'.'.join(map(str, LINUX_GLIBC))}: build it with desktop/linux/build.sh")
            odd = set(needs) - LINUX_SYSTEM_LIBS - near
        elif HERE == "macos":
            if not macho(path):
                continue
            needs = macho_needs(path)
            odd = {n for n in needs if not n.startswith(("/usr/lib/", "/System/"))
                   and not (n.startswith("@rpath/") and n[len("@rpath/"):] in near)}
        else:
            if path.suffix not in (".exe", ".dll") or path.name in ("node.exe", "yt-dlp.exe"):
                continue
            needs = pe_needs(path)
            odd = (needs & WINDOWS_RUNTIME) - {n.lower() for n in own}
            odd |= {n for n in needs if n.startswith(("tubcal_", "std-"))} - {n.lower() for n in own}
        say(f"{path.name} needs {', '.join(sorted(needs))}")
        if odd:
            sys.exit(f"bundle: {path.name} wants {', '.join(sorted(odd))}, which not every computer has")


def check_private_files(stage):
    """Reject database files, including snapshots renamed without an extension."""
    for path in stage.rglob("*"):
        if not path.is_file():
            continue
        name = path.name.lower()
        if name == ".env" or re.search(r"\.(db|sqlite3?)(?:$|[-.])", name):
            sys.exit(f"bundle: private data file in release folder: {path.relative_to(stage)}")
        with path.open("rb") as file:
            if file.read(16) == b"SQLite format 3\x00":
                sys.exit(f"bundle: database in release folder: {path.relative_to(stage)}")


def tubcal(core, home, *args, store=None, source=None):
    """Run the staged program with folders of its own, and say what it printed."""
    env = {k: v for k, v in os.environ.items() if not k.startswith(("TUBCAL_", "LD_", "DYLD_"))}
    env.update(HOME=str(home), APPDATA=str(home / "roaming"), LOCALAPPDATA=str(home / "local"), TUBCAL_UPDATES="0")
    env.update({f"XDG_{k}_HOME": str(home / k.lower()) for k in ("DATA", "STATE", "CACHE", "CONFIG")})
    env.update(TUBCAL_MODULES_DIR=str(store), TUBCAL_MODULES_FROM=str(source))
    exe = core / TARGETS[HERE]["exe"]
    say(f"$ {exe.name} {' '.join(map(str, args))}")
    done = subprocess.run([str(exe), *map(str, args)], env=env, capture_output=True, text=True, timeout=300)
    print(done.stdout + done.stderr, end="", flush=True)
    if done.returncode:
        sys.exit(f"bundle: the program ended with {done.returncode}")
    return done.stdout.split()


def cmd_check(args):
    out = Path(args.stage).resolve()
    core, parts = out / "core", out / "parts"
    check_private_files(core)
    everything = json.loads((core / "modules.json").read_text(encoding="utf-8"))["parts"]
    if any(p.name.startswith(("libtubcal_", "tubcal_")) and "core" not in p.name for p in core.iterdir()):
        sys.exit("bundle: there's a module in the core's folder")

    with tempfile.TemporaryDirectory() as tmp:
        # what's asked for, what should be on the computer then
        for asked, wanted in (("none", set()), ("news", {"news"}), ("podcasts", {"podcasts", "mpv"}),
                              ("chat", {"chat", "mpv"}), ("calls", {"chat", "calls", "mpv"}), ("games", {"games"}), ("calendar", {"calendar"}), ("phone", {"phone"}),
                              ("assistant", {"assistant", "speech"}), ("all", set(everything)), ("mail", None)):
            home = Path(tmp, "home")
            store, data = home / "modules", home / f"data-{asked}"
            data.mkdir(parents=True, mode=0o700)
            tubcal(core, home, "--modules", asked, store=store, source=parts)
            opened = tubcal(core, home, "--check-backend", data, store=store, source=parts)
            here = {p.name for p in store.iterdir()} if store.is_dir() else set()
            if asked == "all":
                check_private_files(store)
                check_binaries(core, store)
                for tool_name in ("node", "yt-dlp"):
                    exe, = store.glob(f"youtube-tools/*/{TARGETS[HERE][tool_name]}")
                    run([exe, "--version"])
            if wanted is None:
                # the others were taken off
                wanted = {"mail"}
            if here != wanted or set(opened) != wanted & set(LIBRARIES):
                sys.exit(f"bundle: with '{asked}' there's {sorted(here)} on the computer and {opened} opened")
            say(f"with '{asked}': {', '.join(sorted(here)) or 'nothing'} on the computer")
    say("checked the core and every module")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("mpv")
    m.add_argument("out")
    m.add_argument("--os", choices=sorted(TARGETS), default=HERE)
    v = sub.add_parser("speech")
    v.add_argument("out")
    v.add_argument("--os", choices=sorted(TARGETS), default=HERE)
    w = sub.add_parser("webrtc")
    w.add_argument("out")
    w.add_argument("--os", choices=sorted(TARGETS), default=HERE)
    s = sub.add_parser("stage")
    s.add_argument("--build", required=True, help="Cargo's release folder")
    s.add_argument("--std", help="the folder of Rust's standard library (default: rustc's)")
    s.add_argument("--mpv", required=True, help="the folder of libmpv")
    s.add_argument("--out", required=True)
    s.add_argument("--from", dest="source", help="where Tubcal gets the parts (default: this version's release)")
    s.add_argument("--os", choices=sorted(TARGETS), default=HERE)
    c = sub.add_parser("check")
    c.add_argument("stage")
    args = ap.parse_args()
    {"mpv": cmd_mpv, "speech": cmd_speech, "webrtc": cmd_webrtc, "stage": cmd_stage, "check": cmd_check}[args.cmd](args)


if __name__ == "__main__":
    main()
