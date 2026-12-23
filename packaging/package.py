#!/usr/bin/env python3
"""Make the desktop packages for the system this runs on.

    cargo build --release --locked -p pdf-editor-offline-native -p pdf-editor-offline-cli
    python3 packaging/package.py OUTPUT_FOLDER

Linux: .deb and .AppImage. macOS: .dmg. Windows: .zip and, with WiX 3, .msi.
Nothing is signed with a developer certificate. Only the standard library is used.
"""
import hashlib
import json
import os
import pathlib
import platform
import shutil
import subprocess
import sys
import tempfile
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
HERE = ROOT / "packaging"
APP_ID = "io.github.othmaneblial.PdfEditorOffline"
APP, CLI = "pdf-editor-offline-native", "pdf-editor-offline"
# The small program at the start of every AppImage, which mounts the rest.
RUNTIME = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-"
RUNTIME_SHA256 = {
    "x86_64": "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d",
    "aarch64": "00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444",
}


def run(*command, **options):
    print("+", *command, flush=True)
    return subprocess.run([str(part) for part in command], check=True, **options)


def metadata():
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    host = subprocess.run(["rustc", "-vV"], check=True, capture_output=True, text=True).stdout
    host = next(line.split(": ")[1] for line in host.splitlines() if line.startswith("host: "))
    result = subprocess.run(
        [*command, "--filter-platform", host], check=True, capture_output=True, cwd=ROOT
    )
    return json.loads(result.stdout)


def notices(data):
    """The license texts of everything the two programs contain."""
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    pending = [key for key, package in packages.items() if package["name"] in (APP, CLI)]
    seen = set()
    while pending:
        key = pending.pop()
        if key in seen:
            continue
        seen.add(key)
        for dependency in nodes[key]["deps"]:
            if any(kind["kind"] is None for kind in dependency["dep_kinds"]):
                pending.append(dependency["pkg"])
    parts = ["Licenses of the software and fonts inside PDF Editor Offline.\n"]
    for package in sorted((packages[key] for key in seen), key=lambda item: item["name"]):
        folder = pathlib.Path(package["manifest_path"]).parent
        if package["source"] is None and "vendor" not in folder.parts:
            continue
        parts.append(f"\n========== {package['name']} {package['version']} ==========\n")
        parts.append(f"License: {package['license'] or 'see below'}\n")
        if package["repository"]:
            parts.append(f"Source: {package['repository']}\n")
        for file in sorted(folder.iterdir()):
            name = file.name.upper()
            if file.is_file() and name.startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")):
                parts.append(f"\n--- {file.name} ---\n{file.read_text('utf-8', 'replace')}\n")
    fonts = [*(ROOT / "apps/desktop/assets").rglob("*"), ROOT / "crates/pdf-fonts/OFL.txt"]
    found = 0
    for file in sorted(set(fonts)):
        if file.is_file() and file.name.upper().startswith(("LICENSE", "OFL", "COPYING")):
            found += 1
            parts.append(f"\n========== {file.parent.relative_to(ROOT).as_posix()} ==========\n")
            parts.append(file.read_text("utf-8", "replace"))
    if not found:
        sys.exit("The licenses of the bundled fonts are missing")
    return "".join(parts)


def place(source, target, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def linux_tree(tree, binaries, texts):
    """The files of the program below a /usr folder."""
    for name in (APP, CLI):
        place(binaries / name, tree / "usr/bin" / name, 0o755)
    share = tree / "usr/share"
    linux = HERE / "linux"
    place(linux / f"{APP_ID}.desktop", share / f"applications/{APP_ID}.desktop")
    place(linux / f"{APP_ID}.metainfo.xml", share / f"metainfo/{APP_ID}.metainfo.xml")
    icons = share / "icons/hicolor"
    place(HERE / "icons/icon.svg", icons / f"scalable/apps/{APP_ID}.svg")
    for size in (48, 256, 512):
        place(HERE / f"icons/icon-{size}.png", icons / f"{size}x{size}/apps/{APP_ID}.png")
    place(ROOT / "LICENSE", share / f"doc/{CLI}/copyright")
    (share / f"doc/{CLI}/THIRD_PARTY_NOTICES.txt").write_text(texts, "utf-8")
    for folder in [tree, *tree.rglob("*")]:
        if folder.is_dir():
            folder.chmod(0o755)


def make_deb(work, output, binaries, texts, version):
    architecture = {"x86_64": "amd64", "aarch64": "arm64"}[platform.machine()]
    tree = work / "deb"
    linux_tree(tree, binaries, texts)
    size = sum(file.stat().st_size for file in tree.rglob("*") if file.is_file()) // 1024
    control = tree / "DEBIAN/control"
    control.parent.mkdir()
    control.parent.chmod(0o755)
    control.write_text(
        f"""Package: {CLI}
Version: {version.replace("-", "~")}
Architecture: {architecture}
Maintainer: Othmane BLIAL <OthmaneBlial@users.noreply.github.com>
Installed-Size: {size}
Depends: libc6 (>= 2.35), libgl1, libxkbcommon0, libxkbcommon-x11-0
Recommends: libwayland-client0, xdg-desktop-portal
Suggests: tesseract-ocr
Section: text
Priority: optional
Homepage: https://github.com/OthmaneBlial/pdf-editor-offline
Description: Edit PDF documents on your own computer
 Change the text of existing documents, arrange pages, fill in forms, add notes
 and signatures, protect copies and remove private data. Works without a network.
""",
        "utf-8",
    )
    target = output / f"{CLI}_{version.replace('-', '~')}_{architecture}.deb"
    run("dpkg-deb", "--root-owner-group", "--build", tree, target)


def make_appimage(work, output, binaries, texts, version):
    machine = platform.machine()
    tree = work / "AppDir"
    linux_tree(tree, binaries, texts)
    place(HERE / f"linux/{APP_ID}.desktop", tree / f"{APP_ID}.desktop")
    place(HERE / "icons/icon-256.png", tree / f"{APP_ID}.png")
    place(HERE / "icons/icon-256.png", tree / ".DirIcon")
    (tree / "AppRun").symlink_to(f"usr/bin/{APP}")
    runtime = urllib.request.urlopen(RUNTIME + machine, timeout=60).read()
    if hashlib.sha256(runtime).hexdigest() != RUNTIME_SHA256[machine]:
        sys.exit("The AppImage runtime is not the expected file")
    image = work / "image.squashfs"
    run("mksquashfs", tree, image, "-root-owned", "-noappend", "-quiet", "-comp", "zstd")
    target = output / f"PDF-Editor-Offline-{version}-{machine}.AppImage"
    target.write_bytes(runtime + image.read_bytes())
    target.chmod(0o755)


def make_dmg(work, output, binaries, texts, version):
    bundle = work / "dmg/PDF Editor Offline.app"
    inside = bundle / "Contents"
    for name in (APP, CLI):
        place(binaries / name, inside / "MacOS" / name, 0o755)
    place(HERE / "icons/icon.icns", inside / "Resources/icon.icns")
    place(ROOT / "LICENSE", inside / "Resources/LICENSE.txt")
    (inside / "Resources/THIRD_PARTY_NOTICES.txt").write_text(texts, "utf-8")
    plist = (HERE / "macos/Info.plist").read_text("utf-8")
    plist = plist.replace("@NUMBERS@", version.split("-")[0])
    (inside / "Info.plist").write_text(plist, "utf-8")
    # Without a developer identity; Apple silicon refuses programs with no signature at all.
    run("codesign", "--force", "--deep", "--sign", "-", bundle)
    run("codesign", "--verify", "--deep", "--strict", bundle)
    (work / "dmg/Applications").symlink_to("/Applications")
    target = output / f"PDF-Editor-Offline-{version}-{platform.machine()}.dmg"
    command = ["hdiutil", "create", "-volname", "PDF Editor Offline", "-format", "UDZO"]
    run(*command, "-srcfolder", work / "dmg", target)


def make_windows(work, output, binaries, texts, version):
    folder = work / f"PDF-Editor-Offline-{version}"
    for name in (APP, CLI):
        place(binaries / f"{name}.exe", folder / f"{name}.exe")
    place(ROOT / "LICENSE", folder / "LICENSE.txt")
    (folder / "THIRD_PARTY_NOTICES.txt").write_text(texts, "utf-8")
    name = output / f"PDF-Editor-Offline-{version}-windows-x64"
    shutil.make_archive(str(name), "zip", work, folder.name)
    wix = os.environ.get("WIX")
    if not wix:
        print("WiX 3 is not installed: no .msi was made")
        return
    place(HERE / "icons/icon.ico", folder / "icon.ico")
    tools = pathlib.Path(wix) / "bin"
    compiled = work / "installer.wixobj"
    numbers = version.split("-")[0]
    options = ["-nologo", "-arch", "x64", f"-dVersion={numbers}", f"-dSource={folder}"]
    run(tools / "candle.exe", *options, "-o", compiled, HERE / "windows/installer.wxs")
    # ICE91 and ICE64 are notes about per-user folders, which is what we want.
    quiet = ["-sice:ICE91", "-sice:ICE64", "-sice:ICE38", "-sice:ICE43", "-sice:ICE57"]
    run(tools / "light.exe", "-nologo", *quiet, "-o", f"{name}.msi", compiled)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    output = pathlib.Path(sys.argv[1]).resolve()
    output.mkdir(parents=True, exist_ok=True)
    if any(output.iterdir()):
        sys.exit("The output folder is not empty")
    data = metadata()
    version = next(item["version"] for item in data["packages"] if item["name"] == APP)
    binaries = pathlib.Path(data["target_directory"]) / "release"
    texts = notices(data)
    with tempfile.TemporaryDirectory() as folder:
        work = pathlib.Path(folder)
        system = platform.system()
        if system == "Linux":
            make_deb(work, output, binaries, texts, version)
            make_appimage(work, output, binaries, texts, version)
        elif system == "Darwin":
            make_dmg(work, output, binaries, texts, version)
        elif system == "Windows":
            make_windows(work, output, binaries, texts, version)
        else:
            sys.exit(f"No package format for {system}")
    lines = []
    for file in sorted(output.iterdir()):
        digest = hashlib.sha256(file.read_bytes()).hexdigest()
        lines.append(f"{digest}  {file.name}\n")
    (output / f"SHA256SUMS-{platform.system()}-{platform.machine()}.txt").write_text(
        "".join(lines), "utf-8", newline="\n"
    )
    print("".join(lines), end="")


if __name__ == "__main__":
    main()
