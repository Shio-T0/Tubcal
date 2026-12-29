#!/usr/bin/env python3
"""Gathers a build's APKs into a release: Tubcal-Android.apk (the app), one APK per
module, and tubcal-android.json, the list a phone reads (core/Releases.kt).

  bundle.py release|debug OUT         gather app/ and every module into OUT
  bundle.py check OUT                 what's in OUT is whole, signed with one key and for a phone
  bundle.py serve PORT FOLDER...      stand in for GitHub with folders made by the above,
                                      so a debug build can be tried against them
"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
LIST = "tubcal-android.json"


def gather(kind: str, out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    meta = json.loads((HERE / f"app/build/outputs/apk/{kind}/output-metadata.json").read_text())
    base = meta["elements"][0]
    files = {}

    def put(name: str, src: Path, to: str) -> None:
        shutil.copyfile(src, out / to)
        data = (out / to).read_bytes()
        files[name] = {"name": to, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()}

    put("base", HERE / f"app/build/outputs/apk/{kind}" / base["outputFile"], "Tubcal-Android.apk")
    for made in sorted([*HERE.glob(f"parts/*/build/outputs/apk/{kind}/output-metadata.json"), *HERE.glob(f"rooms/*/build/outputs/apk/{kind}/output-metadata.json")]):
        m = json.loads(made.read_text())
        name = made.parents[4].name
        if m["elements"][0]["versionCode"] not in (0, base["versionCode"]):
            sys.exit(f"{name} is of another version than the app: build everything again")
        put(name, made.parent / m["elements"][0]["outputFile"], f"tubcal-android-{name}.apk")
    (out / LIST).write_text(json.dumps({"version": base["versionName"], "code": base["versionCode"], "min_sdk": meta.get("minSdkVersionForDexing", 29), "files": files}, indent=1) + "\n")
    print(f"{base['versionName']} ({base['versionCode']}): " + ", ".join(f"{k} {v['size'] / 1e6:.1f} MB" for k, v in files.items()))


def tool(name: str) -> str:
    """One of the SDK's build tools, the newest there is."""
    sdk = os.environ.get("ANDROID_HOME") or re.search(r"(?m)^sdk\.dir=(.*)$", (HERE / "local.properties").read_text())[1]
    return str(max(Path(sdk, "build-tools").glob(f"[0-9]*/{name}"), key=lambda p: [int(n) for n in re.findall(r"\d+", p.parent.name)[:3]]))


def check(out: Path) -> None:
    files = json.loads((out / LIST).read_text())["files"]
    wanted = {"base"} | {p.name for kind in ("parts", "rooms") for p in (HERE / kind).iterdir() if (p / "build.gradle.kts").is_file()}
    if set(files) != wanted:
        sys.exit(f"the list and the modules differ: {sorted(set(files) ^ wanted)}")
    keys = {}
    for name, f in files.items():
        apk = out / f["name"]
        data = apk.read_bytes()
        if (len(data), hashlib.sha256(data).hexdigest()) != (f["size"], f["sha256"]):
            sys.exit(f"{apk.name} isn't what the list says")
        # libraries are used from inside the APK: whole pages, of 16 KB on newer phones
        subprocess.run([tool("zipalign"), "-c", "-P", "16", "4", str(apk)], check=True, stdout=subprocess.DEVNULL)
        with zipfile.ZipFile(apk) as z:
            for lib in [n for n in z.namelist() if n.startswith("lib/")]:
                if not lib.startswith("lib/arm64-v8a/"):
                    sys.exit(f"{apk.name} has {lib}")
        said = subprocess.run([tool("apksigner"), "verify", "--print-certs", str(apk)], capture_output=True, text=True)
        keys[name] = (re.findall(r"certificate SHA-256 digest: (\w+)", said.stdout) or ["none"])[0] if said.returncode == 0 else "none"
    if len(set(keys.values())) != 1:
        sys.exit(f"signed with different keys: {keys}")
    key = keys["base"]
    if key == "none" and os.environ.get("TUBCAL_KEYSTORE"):
        sys.exit("there was a key, and the APKs aren't signed")
    print(f"{len(files)} APKs, " + ("not signed: no phone takes them" if key == "none" else f"signed with {key}"))


def serve(port: int, folders: list[Path]) -> None:
    releases = {json.loads((f / LIST).read_text())["version"]: f for f in folders}

    class Answer(BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/releases":
                rows = [{"tag_name": f"desktop-v{v}", "draft": False, "prerelease": False, "assets": [{"name": p.name} for p in f.iterdir()]} for v, f in releases.items()]
                return self.give(json.dumps(rows).encode())
            part = path.split("/")
            if len(part) == 5 and part[1:3] == ["releases", "download"]:
                folder = releases.get(part[3].removeprefix("desktop-v"))
                names = {p.name: p for p in folder.iterdir()} if folder else {}
                if part[4] in names:
                    return self.give(names[part[4]].read_bytes())
            self.send_error(404)

        def give(self, data: bytes) -> None:
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    print("http://127.0.0.1:%d" % port, *releases, flush=True)
    ThreadingHTTPServer(("127.0.0.1", port), Answer).serve_forever()


if __name__ == "__main__":
    match sys.argv[1:]:
        case [("release" | "debug") as kind, out]:
            gather(kind, Path(out))
        case ["check", out]:
            check(Path(out))
        case ["serve", port, *folders] if folders:
            serve(int(port), [Path(f) for f in folders])
        case _:
            sys.exit(__doc__)
