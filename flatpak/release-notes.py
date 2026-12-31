import sys
import tomllib
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
METAINFO = ROOT / "flatpak" / "io.github.novakr12.SoundscapeDesktop.metainfo.xml"
NATIVE_METAINFO = ROOT / "flatpak" / "io.github.novakr12.SoundscapeNative.metainfo.xml"
DESKTOP_MANIFESTS = (
    "apps/desktop/Cargo.toml",
    "crates/core/Cargo.toml",
    "crates/protocol/Cargo.toml",
    "apps/desktop-window/Cargo.toml",
)
NATIVE_MANIFESTS = ("apps/native/Cargo.toml",)


def text(element):
    return " ".join("".join(element.itertext()).split())


def markdown(description):
    lines = []
    for element in description:
        if element.tag == "p":
            lines += [text(element), ""]
        elif element.tag in ("ul", "ol"):
            lines += [f"- {text(item)}" for item in element.findall("li")] + [""]
    return lines


def main():
    if len(sys.argv) != 2:
        sys.exit("Usage: release-notes.py <tag, like v0.17.2 or native-v0.1.0>")
    tag = sys.argv[1]
    if tag.startswith("native-v"):
        native = True
        version = tag.removeprefix("native-v")
        manifests = NATIVE_MANIFESTS
        metainfo_path = NATIVE_METAINFO
        metainfo_label = "the newest native metainfo release"
    elif tag.startswith("v"):
        native = False
        version = tag.removeprefix("v")
        manifests = DESKTOP_MANIFESTS
        metainfo_path = METAINFO
        metainfo_label = "the newest metainfo release"
    else:
        sys.exit("Usage: release-notes.py <tag, like v0.17.2 or native-v0.1.0>")

    if not version:
        sys.exit("Usage: release-notes.py <tag, like v0.17.2 or native-v0.1.0>")

    versions = [
        (path, tomllib.loads((ROOT / path).read_text())["package"]["version"])
        for path in manifests
    ]
    releases = ElementTree.parse(metainfo_path).getroot().findall("./releases/release")
    newest = releases[0].get("version") if releases else None
    problems = [
        f"{name} says {found}"
        for name, found in (*versions, (metainfo_label, newest))
        if found != version
    ]
    if problems:
        sys.exit(f"Tag {tag} doesn't match: " + ", ".join(problems))

    release = releases[0]
    description = release.find("description")
    lines = markdown(description) if description is not None else []
    if native:
        lines += [
            "## Install",
            "",
            f"- **Flatpak**: download `soundscape-native-{version}-x86_64.flatpak` and run:",
            "",
            "```bash",
            f"flatpak install --user soundscape-native-{version}-x86_64.flatpak",
            "```",
            "",
            f"- **Ubuntu / Debian (`.deb`)**: download `soundscape-native_{version}_amd64.deb` and run:",
            "",
            "```bash",
            f"sudo apt install ./soundscape-native_{version}_amd64.deb",
            "```",
            "",
            "- **Arch (AUR)**: install `soundscape-native`",
            "",
            f"- **Windows**: download `soundscape-native-{version}-x86_64-setup.exe` or `soundscape-native-{version}-x86_64-portable.zip`.",
            "",
            "You need a Soundscape server new enough to have desktop app support (or use Local Files in Soundscape Native).",
        ]
    else:
        lines += [
            "## Install",
            "",
            f"- **Flatpak**: download `soundscape-desktop-{version}-x86_64.flatpak` and run:",
            "",
            "```bash",
            f"flatpak install --user soundscape-desktop-{version}-x86_64.flatpak",
            "```",
            "",
            f"- **Ubuntu / Debian (`.deb`)**: download `soundscape-desktop_{version}_amd64.deb` and run:",
            "",
            "```bash",
            f"sudo apt install ./soundscape-desktop_{version}_amd64.deb",
            "```",
            "",
            "- **Arch (AUR)**: install `soundscape-desktop-bin`",
            "",
            f"- **Windows**: download `soundscape-desktop-{version}-x86_64-setup.exe` or `soundscape-desktop-{version}-x86_64-portable.zip`.",
            "",
            "You need a Soundscape server new enough to have desktop app support.",
        ]
    print("\n".join(lines))


main()
