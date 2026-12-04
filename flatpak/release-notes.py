import sys
import tomllib
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
METAINFO = ROOT / "flatpak" / "io.github.novakr12.SoundscapeDesktop.metainfo.xml"
NATIVE_METAINFO = ROOT / "flatpak" / "io.github.novakr12.SoundscapeNative.metainfo.xml"
MANIFESTS = (
    "Cargo.toml",
    "core/Cargo.toml",
    "native-ui/Cargo.toml",
    "protocol/Cargo.toml",
    "window/Cargo.toml",
)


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
        sys.exit("Usage: release-notes.py <tag, like v0.2.0>")
    tag = sys.argv[1]
    version = tag.removeprefix("v")
    versions = [
        (path, tomllib.loads((ROOT / path).read_text())["package"]["version"])
        for path in MANIFESTS
    ]
    releases = ElementTree.parse(METAINFO).getroot().findall("./releases/release")
    newest = releases[0].get("version") if releases else None
    native_releases = ElementTree.parse(NATIVE_METAINFO).getroot().findall("./releases/release")
    native_newest = native_releases[0].get("version") if native_releases else None
    problems = [
        f"{name} says {found}"
        for name, found in (
            *versions,
            ("the newest metainfo release", newest),
            ("the newest native metainfo release", native_newest),
        )
        if found != version
    ]
    if problems:
        sys.exit(f"Tag {tag} doesn't match: " + ", ".join(problems))
    release = releases[0]
    description = release.find("description")
    lines = markdown(description) if description is not None else []
    lines += [
        "## Install",
        "",
        f"Download `soundscape-desktop-{version}-x86_64.flatpak` (or `soundscape-native-{version}-x86_64.flatpak` for the native player) below and run:",
        "",
        "```",
        f"flatpak install --user soundscape-desktop-{version}-x86_64.flatpak",
        f"flatpak install --user soundscape-native-{version}-x86_64.flatpak",
        "```",
        "",
        f"On Windows, download `soundscape-desktop-{version}-x86_64-setup.exe` / `-portable.zip` or standalone `soundscape-native-{version}-x86_64-setup.exe` / `-portable.zip`.",
        "",
        "You need a Soundscape server new enough to have desktop app support.",
    ]
    print("\n".join(lines))


main()
