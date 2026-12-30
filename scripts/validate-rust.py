#!/usr/bin/env python3
"""Build and exercise the existing Rust prototype from a relocatable local package."""
import argparse
from array import array
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import shutil
import subprocess
import zipfile

from prepare import ROOT, WORK, ort_name

OUTPUT = WORK / "validation"
STAGE = OUTPUT / "distribution"
TINY = WORK / "tiny-lite"
CAPY = WORK / "capy"
ORT = WORK / "tools" / ort_name()
FIXTURES = WORK / "fixtures"
MODEL = "capy_nano_tts_stream_int8_min_perrow.onnx"
WINDOWS = platform.system() == "Windows"
MAC = platform.system() == "Darwin"
EXE = STAGE / ("voice-rust.exe" if WINDOWS else "voice-rust")
ARCHIVE = OUTPUT / ("voice-rust.zip" if WINDOWS else "voice-rust.tar.gz")
EXPECTED_WORDS = ["อุปกรณ์พร้อมใช้งานแล้วครับ", "อุณหภูมิปัจจุบัน", "25", "องศาเซลเซียส"]


def build(target):
    OUTPUT.mkdir(parents=True, exist_ok=True)
    if STAGE.exists():
        shutil.rmtree(STAGE)
    STAGE.mkdir()
    subprocess.run(["cargo", "build", "--offline", "--release", "--features", "c-api",
                    "--target", target, "--manifest-path", TINY / "Cargo.toml"], check=True)
    tiny_lib = TINY / "target" / target / "release"
    includes = (TINY / "include", ORT / "include")
    if WINDOWS:
        obj = OUTPUT / "engine.obj"
        subprocess.run(["cl", "/nologo", "/std:c11", "/O2", "/MD", "/c", ROOT / "native/engine.c",
                        *(f"/I{path}" for path in includes), f"/Fo{obj}"], check=True, cwd=OUTPUT)
        subprocess.run(["lib", "/nologo", f"/OUT:{OUTPUT / 'engine.lib'}", obj], check=True)
        link_args = []
    else:
        obj = OUTPUT / "engine.o"
        subprocess.run([os.environ.get("CC", "cc"), "-std=c11", "-O3", "-Wall", "-Wextra", "-Werror",
                        "-c", ROOT / "native/engine.c", *(f"-I{path}" for path in includes),
                        "-o", obj], check=True)
        subprocess.run(["ar", "rcs", OUTPUT / "libengine.a", obj], check=True)
        # ELF RPATH propagates to the bundled C++ runtime needed by ONNX Runtime.
        rpath = "@loader_path/lib" if MAC else "$ORIGIN/lib,--disable-new-dtags"
        link_args = ["-C", f"link-arg=-Wl,-rpath,{rpath}"]
    subprocess.run(["rustc", "--target", target, "--edition", "2024", "-C", "opt-level=3",
                    "-C", "strip=symbols", "-L", f"native={OUTPUT}", "-L", f"native={tiny_lib}",
                    "-L", f"native={ORT / 'lib'}", "-l", "static=engine", "-l", "static=tinyasr",
                    "-l", "dylib=onnxruntime", *link_args,
                    "-o", EXE, ROOT / "rust-prototype/src/main.rs"], check=True)


def package():
    runtime = STAGE if WINDOWS else STAGE / "lib"
    runtime.mkdir(exist_ok=True)
    pattern = "*.dll" if WINDOWS else "libonnxruntime*.dylib" if MAC else "libonnxruntime.so*"
    for library in (ORT / "lib").glob(pattern):
        # Preserve relative SONAME links in the Unix tarball. Skip the Linux provider
        # helper, which is not needed by this CPU-only graph.
        destination = runtime / library.name
        destination.unlink(missing_ok=True)
        shutil.copy2(library, destination, follow_symlinks=False)
    if WINDOWS:
        redist = Path(os.environ["VCToolsRedistDir"]) / "x64"
        crt = sorted(redist.glob("Microsoft.VC*.CRT/*.dll"))
        if not crt:
            raise RuntimeError(f"No app-local MSVC CRT DLLs under {redist}")
        for library in crt:
            shutil.copy2(library, runtime)
    if not WINDOWS and not MAC:
        for name in ("libstdc++.so.6", "libgcc_s.so.1"):
            compiler = os.environ.get("CC", "cc")
            path = Path(subprocess.check_output([compiler, f"-print-file-name={name}"],
                                                text=True).strip())
            if not path.is_absolute() or not path.is_file():
                raise RuntimeError(f"{compiler} did not locate {name}")
            shutil.copy2(path, runtime / name)
    models = STAGE / "models"
    models.mkdir(exist_ok=True)
    for model in (WORK / "th-lo.tzf", WORK / "silero_vad.onnx",
                  CAPY / "docs/model" / MODEL, CAPY / "docs/model/voices/clean_male.bin"):
        shutil.copy2(model, models)
    notices = STAGE / "notices"
    notices.mkdir(exist_ok=True)
    for source, name in (
        (TINY / "LICENSE", "tinyasr-LICENSE"), (WORK / "silero-LICENSE", "silero-LICENSE"),
        (CAPY / "LICENSE", "capy-LICENSE"), (CAPY / "NOTICE.md", "capy-NOTICE.md"),
        (CAPY / "THIRD_PARTY_LICENSES/CC-BY-4.0.txt", "capy-CC-BY-4.0.txt"),
        (ORT / "LICENSE", "onnxruntime-LICENSE"),
        (ORT / "ThirdPartyNotices.txt", "onnxruntime-ThirdPartyNotices.txt"),
    ):
        shutil.copy2(source, notices / name)
    if not WINDOWS and not MAC:
        for package_name in ("libstdc++6", "libgcc-s1"):
            notice = Path("/usr/share/doc") / package_name / "copyright"
            if notice.is_file():
                shutil.copy2(notice, notices / f"{package_name}-copyright")
    files = {p.relative_to(STAGE).as_posix(): p.stat().st_size for p in sorted(STAGE.rglob("*"))
             if p.is_file() and not p.is_symlink()}
    shutil.make_archive(str(OUTPUT / "voice-rust"), "zip" if WINDOWS else "gztar", root_dir=STAGE)
    return {"unpacked_bytes": sum(files.values()), "archive_bytes": ARCHIVE.stat().st_size,
            "archive_type": "zip" if WINDOWS else "tar.gz", "files_bytes": files}


def collect_dependencies():
    if WINDOWS:
        binaries = [EXE, *STAGE.glob("*.dll")]
        command = ["dumpbin", "/dependents"]
    else:
        binaries = [EXE, *[p for p in (STAGE / "lib").iterdir() if not p.is_symlink()]]
        command = ["otool", "-L"] if MAC else ["ldd"]
    report = {}
    for binary in sorted(binaries):
        listing = subprocess.check_output([*command, binary], text=True, cwd=STAGE)
        if "not found" in listing:
            raise RuntimeError(listing)
        if binary == EXE and not WINDOWS and not MAC:
            for name in ("libonnxruntime.so", "libstdc++.so.6", "libgcc_s.so.1"):
                prefix = f"=> {STAGE / 'lib' / name}"
                if not any(prefix in line for line in listing.splitlines()):
                    raise RuntimeError(f"The packaged executable did not resolve {name} locally")
        report[binary.name] = [line.strip().replace(str(STAGE), "distribution").split(" (0x")[0]
                               for line in listing.splitlines() if line.strip()]
    return report


def run(executable, mode, names, fixture):
    output = OUTPUT / f"{mode}.out"
    env = os.environ.copy()
    env.pop("LD_LIBRARY_PATH", None)
    env.pop("DYLD_LIBRARY_PATH", None)
    if mode == "stt-stream":
        env["VOICE_VALIDATION_PACED"] = "1"
    else:
        env.pop("VOICE_VALIDATION_PACED", None)
    done = subprocess.run([executable, mode, *(executable.parent / "models" / name for name in names),
                           fixture, output, "1"], cwd=executable.parent, env=env, text=True,
                          check=True, stdout=subprocess.PIPE)
    rows = {}
    for line in done.stdout.splitlines():
        name, *values = line.split(",")
        rows[name] = list(map(int, values))
    data = output.read_bytes()
    return {"load_ns": rows["load"][0], "inference_ns": rows["infer"][0],
            "first_output_ns": rows["infer"][1], "output_sha256": hashlib.sha256(data).hexdigest()}, rows, data


def validate(report, executable, paced_only):
    speech = FIXTURES / "speech.f32"
    models = ("th-lo.tzf", "silero_vad.onnx")
    report["fixture_sha256"] = {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
                                for p in (speech, FIXTURES / "queue.i64")}
    if not paced_only:
        metrics, _, raw = run(executable, "stt", models, speech)
        words = [word["text"] for line in raw.splitlines() for word in json.loads(line)]
        report["stt"] = {**metrics, "words": words}
        if words != EXPECTED_WORDS:
            raise ValueError("File STT transcript differs from the Phase 0 fixture reference")
        metrics, _, raw = run(executable, "tts", (MODEL, "clean_male.bin"), FIXTURES / "queue.i64")
        samples = array("f")
        samples.frombytes(raw)
        peak = max(map(abs, samples), default=0)
        report["tts"] = {**metrics, "samples": len(samples), "peak": peak}
        if len(samples) != 66300 or peak <= 0.001 or not all(map(math.isfinite, samples)):
            raise ValueError("TTS did not return the expected non-silent, finite PCM")
    metrics, rows, raw = run(executable, "stt-stream", models, speech)
    events = [event for line in raw.splitlines() for event in json.loads(line)]
    partials = [event for event in events if event["type"] == "partial"
                and (event["open"] or event["tail"])]
    words = [word["text"] for event in events if event["type"] == "commit" for word in event["words"]]
    max_lag, ingest_done, end = rows["pace"]
    capture = (speech.stat().st_size // 4) * 62500
    report["paced_stt"] = {
        **metrics, "capture_ns": capture, "max_block_delivery_lag_ns": max_lag,
        "end_of_ingestion_lag_ns": ingest_done - capture, "finalization_after_capture_ns": end - capture,
        "within_one_block_lag": max(max_lag, ingest_done - capture) <= 100_000_000,
        "partials_with_text": len(partials), "committed_words": words,
    }
    if not partials or words != EXPECTED_WORDS or end < capture:
        raise ValueError("Paced STT did not return the expected partials and final transcript")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", help="native Rust host target")
    parser.add_argument("--paced-only", action="store_true", help="run only the paced STT inference check")
    args = parser.parse_args()
    target = args.target
    compiler = subprocess.check_output(["rustc", "-vV"], text=True)
    host = next(line.split(": ", 1)[1] for line in compiler.splitlines() if line.startswith("host: "))
    if host != target or (WINDOWS and platform.machine() != "AMD64"):
        raise SystemExit(f"Expected native {target}, got {host} on {platform.machine()}")
    OUTPUT.mkdir(parents=True, exist_ok=True)
    report = {"platform": platform.platform(), "target": target, "rustc": compiler.splitlines()[0]}
    step = "native build"
    try:
        build(target)
        report["build"] = "passed"
        step = "distribution packaging"
        report["distribution"] = package()
        step = "dependency inspection"
        report["runtime_dependencies"] = collect_dependencies()
        step = "inference from relocated distribution"
        # Extract the measured archive at a second path to exercise its loader configuration.
        relocated = OUTPUT / "relocated"
        if relocated.exists():
            shutil.rmtree(relocated)
        relocated.mkdir()
        if WINDOWS:
            with zipfile.ZipFile(ARCHIVE) as archive:
                archive.extractall(relocated)
        else:
            subprocess.run(["tar", "-xzf", ARCHIVE, "-C", relocated], check=True)
        validate(report, relocated / EXE.name, args.paced_only)
        report["validation"] = "passed"
    except Exception as error:
        report["failure"] = {"step": step, "error": str(error)}
        raise
    finally:
        (OUTPUT / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n",
                                            encoding="utf-8")
        print(json.dumps(report, ensure_ascii=True, indent=2))


if __name__ == "__main__":
    main()
