#!/usr/bin/env python3
"""Package the Skill Meister macOS menu bar binary and icon into a .app bundle."""

import argparse
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile

BUNDLE_ID = "com.alcure.skill-meister-menubar"


def build_icns(source_png: Path, dest_icns: Path) -> None:
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "SkillMeister.iconset"
        iconset.mkdir()
        specs = [
            ("icon_16x16.png", 16),
            ("icon_16x16@2x.png", 32),
            ("icon_32x32.png", 32),
            ("icon_32x32@2x.png", 64),
            ("icon_128x128.png", 128),
            ("icon_128x128@2x.png", 256),
            ("icon_256x256.png", 256),
            ("icon_256x256@2x.png", 512),
            ("icon_512x512.png", 512),
            ("icon_512x512@2x.png", 1024),
        ]
        for filename, size in specs:
            subprocess.run(
                ["sips", "-z", str(size), str(size), str(source_png), "--out", str(iconset / filename)],
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
        subprocess.run(
            ["iconutil", "-c", "icns", str(iconset), "-o", str(dest_icns)],
            check=True,
        )


def package_app(binary: Path, icon_png: Path, output: Path, version: str) -> None:
    if output.suffix != ".app":
        raise ValueError("output path must end in .app")
    if output.exists():
        shutil.rmtree(output)
    macos_dir = output / "Contents" / "MacOS"
    res_dir = output / "Contents" / "Resources"
    macos_dir.mkdir(parents=True)
    res_dir.mkdir(parents=True)

    dst_bin = macos_dir / "skill-meister-menubar"
    shutil.copy2(binary, dst_bin)
    dst_bin.chmod(0o755)

    build_icns(icon_png, res_dir / "SkillMeister.icns")
    subprocess.run(
        [
            "sips",
            "-z",
            "64",
            "64",
            str(icon_png),
            "--out",
            str(res_dir / "SkillMeisterMenuBar.png"),
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    with (output / "Contents" / "Info.plist").open("wb") as fh:
        plistlib.dump(
            {
                "CFBundleIdentifier": BUNDLE_ID,
                "CFBundleName": "Skill Meister",
                "CFBundleDisplayName": "Skill Meister",
                "CFBundleExecutable": "skill-meister-menubar",
                "CFBundlePackageType": "APPL",
                "CFBundleInfoDictionaryVersion": "6.0",
                "CFBundleIconFile": "SkillMeister",
                "CFBundleShortVersionString": version,
                "CFBundleVersion": version,
                "LSUIElement": True,
                "NSHighResolutionCapable": True,
            },
            fh,
        )


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("binary", type=Path)
    ap.add_argument("icon_png", type=Path)
    ap.add_argument("output", type=Path)
    ap.add_argument("version", default="0.1.0", nargs="?")
    args = ap.parse_args()
    package_app(args.binary, args.icon_png, args.output, args.version)
