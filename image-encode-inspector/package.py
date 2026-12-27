"""Makes the zip for a release, after build.bat:  python package.py 0.1.0

It holds the two programs, the tracers' source (for Tracers > Rebuild), and the licenses of everything that is
built in. Only what is listed here goes in: not settings.json, kept builds or vship.

Build a release in a folder without your name in its path, with CARGO_HOME in such a folder too: the programs
contain the paths of their source files. This script stops when it finds your user folder in them.
"""
import json
import os
import re
import subprocess
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
TARGET = "x86_64-pc-windows-msvc"
PROGRAMS = ["EncodeInspector.exe", "encoders/tracers.exe"]
FILES = ["README.md", ".cargo/config.toml", "tracers/Cargo.toml", "tracers/Cargo.lock", "tracers/build.rs", "tracers/src/main.rs"]
LICENSE_FILE = re.compile(r"^(licen[sc]e|copying|copyright|notice|patents|unlicense)", re.I)

# C and C++ code that build scripts download or that crates carry: (name, folder in target/release/build, files)
NATIVE = [
    ("libaom", "libaom-*", ["LICENSE", "PATENTS", "third_party/fastfeat/LICENSE", "third_party/vector/LICENSE", "third_party/x86inc/LICENSE", "third_party/highway/LICENSE-BSD3"]),
    ("SVT-AV1-HDR", "SVT-AV1-HDR-*", ["LICENSE.md", "LICENSE-BSD2.md", "PATENTS.md", "third_party/fastfeat/LICENSE", "third_party/safestringlib/LICENSE"]),
    ("jpegli", "jpegli-*", ["LICENSE"]),
    ("Highway", "highway-*", ["LICENSE"]),
    ("libjpeg-turbo (headers)", "libjpeg-turbo-*", ["LICENSE.md"]),
]
VENDORED = {"libwebp-sys": ["vendor/COPYING", "vendor/PATENTS"], "libdeflate-sys": ["libdeflate/COPYING"]}
# crates that come without their license's text
MISSING = {
    "alloc-stdlib": "rust-alloc-no-stdlib", "clipboard-win": "BSL-1.0", "selectors": "MPL-2.0",
    "webview2-com": "webview2-rs", "webview2-com-macros": "webview2-rs", "webview2-com-sys": "webview2-rs",
}
HEADER = """The programs in this folder contain the work of others, under the licenses below.

This software is based in part on the work of the Independent JPEG Group.

Parts under the Mozilla Public License 2.0 (marked MPL-2.0) are used unchanged. Their source is at
https://crates.io/crates/<name>/<version>.
"""


def packages(folder):
    """The crates that end up in the program: not those that only build scripts use."""
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET], cwd=folder, check=True, capture_output=True)
    meta = json.loads(out.stdout)
    by_id = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, todo = set(), [meta["resolve"]["root"]]
    while todo:
        i = todo.pop()
        if i not in seen:
            seen.add(i)
            todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return [by_id[i] for i in seen if by_id[i]["source"]]


def notices():
    parts, texts, missing = [], {}, []

    def add(name, license, files):
        body = "\n\n".join(f.read_text("utf-8", "replace").replace("\r\n", "\n").strip() for f in files)
        texts.setdefault(body, []).append(f"{name}  ({license})" if license else name)

    for name, pattern, files in NATIVE:
        found = [d for d in HERE.glob(f"target/release/build/*/*/out/{pattern}") if d.is_dir()] + [d for d in HERE.glob(f"target/release/build/*/out/{pattern}") if d.is_dir()]
        if not found:
            sys.exit(f"{name}: no source in target, run build.bat first")
        add(name, "", [found[0] / f for f in files])
    crates = {(p["name"], p["version"]): p for folder in (HERE, HERE / "tracers") for p in packages(folder)}
    for (name, version), p in sorted(crates.items()):
        folder = Path(p["manifest_path"]).parent
        files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
        files += [folder / f for f in VENDORED.get(name, [])]
        files += [HERE / "licenses" / f"{MISSING[name]}.txt"] if name in MISSING else []
        if files:
            add(f"{name} {version}", p["license"], files)
        else:
            missing.append(f"{name} {version}  ({p['license']})  {p['repository']}")
    rust = Path(subprocess.run(["rustc", "--print", "sysroot"], check=True, capture_output=True, text=True).stdout.strip())
    add("Rust's standard library", "MIT OR Apache-2.0", [rust / "share/doc/rust/licenses" / f for f in ("MIT.txt", "Apache-2.0.txt")])
    add("Pillow (its resampling, ported)", "MIT-CMU", [HERE / "licenses/pillow.txt"])
    add("Microsoft WebView2 loader", "", [HERE / "licenses/webview2.txt"])
    add("Open Sans (font)", "OFL-1.1", [HERE / "ui/fonts/OFL-OpenSans.txt"])
    add("JetBrains Mono (font)", "OFL-1.1", [HERE / "ui/fonts/OFL-JetBrainsMono.txt"])
    line = "=" * 100
    for body, names in texts.items():
        parts.append(f"{line}\n" + "\n".join(names) + f"\n{line}\n\n{body}\n")
    if missing:
        parts.append(f"{line}\nThese come without a license text of their own; the license is the one named\n{line}\n\n" + "\n".join(missing) + "\n")
    return HEADER + "\n" + "\n\n".join(parts), missing


def main():
    version = sys.argv[1]
    home = os.path.expanduser("~").lower().replace("\\", "/")
    for f in PROGRAMS:
        data = (HERE / f).read_bytes().lower().replace(b"\\", b"/")
        if home.encode() in data or home.encode("utf-16-le") in data:
            sys.exit(f"{f} contains paths of your user folder")
    text, missing = notices()
    print("no license text:", *missing, sep="\n  ")
    name = f"EncodeInspector-{version}-windows-x64"
    out = HERE / "target" / f"{name}.zip"
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for f in PROGRAMS + FILES:
            z.write(HERE / f, f"{name}/{f}")
        z.write(HERE.parent / "LICENSE", f"{name}/LICENSE.txt")
        z.writestr(f"{name}/THIRD-PARTY-LICENSES.txt", text.replace("\n", "\r\n").encode("utf-8"))
    print(out, os.path.getsize(out))


main()
