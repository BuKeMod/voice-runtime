#!/usr/bin/env python3
"""Build or test the HTTP runtime with the prepared, pinned native models and libraries."""
import argparse
import os
from pathlib import Path
import platform
import shutil
import subprocess

from prepare import ROOT, WORK, ort_name

RUNTIME = ROOT / "runtime"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("build", "test"))
    args = parser.parse_args()
    tiny = WORK / "tiny-lite"
    ort = WORK / "tools" / ort_name()
    if not (tiny / "Cargo.toml").is_file() or not (ort / "include/onnxruntime_c_api.h").is_file():
        parser.error("Run python3 scripts/prepare.py first")
    tiny_target = WORK / "runtime-tiny-target"
    subprocess.run(["cargo", "build", "--offline", "--release", "--features", "c-api",
                    "--target-dir", tiny_target, "--manifest-path", tiny / "Cargo.toml"], check=True)
    env = {**os.environ, "VOICE_TINY_SOURCE": str(tiny), "VOICE_TINY_LIB": str(tiny_target / "release"),
           "VOICE_ORT": str(ort), "CARGO_TARGET_DIR": str(RUNTIME / "target")}
    env.pop("CARGO_BUILD_TARGET", None)
    windows = platform.system() == "Windows"
    if windows:
        env["PATH"] = str(ort / "lib") + os.pathsep + env["PATH"]
    command = ["cargo", args.command, "--manifest-path", RUNTIME / "Cargo.toml", "--locked", "--release"]
    subprocess.run(command, env=env, check=True)
    if args.command == "build":
        binary_dir = Path(env["CARGO_TARGET_DIR"]) / "release"
        if windows:
            for dll in (ort / "lib").glob("*.dll"):
                shutil.copy2(dll, binary_dir)
        print(binary_dir / ("voice-runtime.exe" if windows else "voice-runtime"))


if __name__ == "__main__":
    main()
