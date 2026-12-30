#!/usr/bin/env python3
"""Measure identical CPU workloads in fresh processes and validate their output."""
import argparse
from array import array
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
import time

from prepare import ROOT, WORK, ort_name

CAPY = WORK / "capy/docs/model"
FIXTURES = WORK / "fixtures"
CASES = {
    "stt": (WORK / "th-lo.tzf", WORK / "silero_vad.onnx", FIXTURES / "speech.f32"),
    "tts": (CAPY / "capy_nano_tts_stream_int8_min_perrow.onnx",
            CAPY / "voices/clean_male.bin", FIXTURES / "queue.i64"),
}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate(mode, path):
    if mode == "stt":
        segments = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
        words = [word["text"] for segment in segments for word in segment]
        if not words:
            raise ValueError("tinyasr did not return any words")
        return {"segments": len(segments), "words": words}
    samples = array("f")
    samples.frombytes(path.read_bytes())
    if os.sys.byteorder != "little":
        samples.byteswap()
    if not samples or not all(math.isfinite(sample) for sample in samples):
        raise ValueError("Capy output is empty or contains nonfinite samples")
    peak = max(map(abs, samples))
    if peak <= 0.001:
        raise ValueError("Capy output is effectively silent")
    return {"samples": len(samples), "seconds": len(samples) / 24000, "peak": peak}


def run_once(program, mode, paths, output, repeats):
    environment = {**os.environ, "GOMAXPROCS": "1"}
    with output.with_suffix(".timing").open("w+", encoding="utf-8") as timings:
        start = time.perf_counter_ns()
        child = subprocess.Popen([program, mode, *paths, output, str(repeats)],
                                 stdout=timings, env=environment)
        _, status, usage = os.wait4(child.pid, 0)
        wall_ns = time.perf_counter_ns() - start
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode != 0:
            raise RuntimeError(f"{program.name} {mode} exited with {child.returncode}")
        timings.seek(0)
        rows = [line.strip().split(",") for line in timings]
    if len(rows) != repeats + 1 or rows[0][0] != "load" or any(
        len(row) != 3 or row[0] != "infer" for row in rows[1:]
    ):
        raise ValueError(f"Unexpected timing output from {program.name}")
    cpu_seconds = usage.ru_utime + usage.ru_stime
    return {
        "load_ns": int(rows[0][1]),
        "infer_ns": [int(row[1]) for row in rows[1:]],
        "first_output_ns": [int(row[2]) for row in rows[1:]],
        "process_wall_ns": wall_ns,
        "process_user_seconds": usage.ru_utime,
        "process_system_seconds": usage.ru_stime,
        "process_cpu_percent": 100 * cpu_seconds / (wall_ns / 1e9),
        "peak_rss_bytes": usage.ru_maxrss * (1024 if platform.system() == "Linux" else 1),
    }


def summary(runs):
    median = statistics.median
    warm = [value for run in runs for value in run["infer_ns"][1:]]
    first = [value for run in runs for value in run["first_output_ns"][1:] if value >= 0]
    return {
        "median_load_ms": median(run["load_ns"] for run in runs) / 1e6,
        "median_first_infer_ms": median(run["infer_ns"][0] for run in runs) / 1e6,
        "median_warm_infer_ms": median(warm) / 1e6,
        "p95_warm_infer_ms": sorted(warm)[math.ceil(len(warm) * 0.95) - 1] / 1e6,
        "median_warm_first_output_ms": median(first) / 1e6 if first else None,
        "median_process_cpu_ms": 1000 * median(
            run["process_user_seconds"] + run["process_system_seconds"] for run in runs),
        "median_process_cpu_percent": median(run["process_cpu_percent"] for run in runs),
        "max_peak_rss_mib": max(run["peak_rss_bytes"] for run in runs) / 2**20,
    }


def metadata():
    system = platform.system()
    processor = platform.processor()
    cpu_limit = None
    if system == "Linux":
        cpuinfo = Path("/proc/cpuinfo").read_text()
        processor = next((line.split(":", 1)[1].strip() for line in cpuinfo.splitlines()
                          if line.startswith("model name")), processor)
        cpu_max = Path("/sys/fs/cgroup/cpu.max")
        cpu_limit = cpu_max.read_text().strip() if cpu_max.is_file() else None
    return {
        "platform": platform.platform(),
        "processor": processor,
        "cpu_affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
        "cgroup_cpu_max": cpu_limit,
        "tool_versions": {
            name: subprocess.check_output(command, cwd=ROOT, text=True).splitlines()[0]
            for name, command in {
                "go": ["go", "version"], "rustc": ["rustc", "--version"],
                "cc": [os.environ.get("CC", "cc"), "--version"], "ffmpeg": ["ffmpeg", "-version"],
            }.items()
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pairs", type=int, default=6)
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--output", type=Path, default=WORK / "benchmark.json")
    args = parser.parse_args()
    if args.pairs < 1 or args.repeats < 2:
        parser.error("use at least one pair and two repeats")
    if platform.system() not in ("Linux", "Darwin"):
        parser.error("resource accounting is implemented for Linux and macOS")
    programs = {name: WORK / "bin" / f"voice-{name}" for name in ("go", "rust")}
    results = {"host": metadata(), "pairs": args.pairs, "repeats": args.repeats, "binaries": {},
               "cases": {}}
    linker = ["ldd"] if platform.system() == "Linux" else ["otool", "-L"]
    ort_lib = WORK / "tools" / ort_name() / "lib"
    results["ort_shared_files_bytes"] = {
        path.name: path.stat().st_size for path in sorted(ort_lib.iterdir())
        if path.is_file() and not path.is_symlink() and (".so" in path.name or path.suffix == ".dylib")
    }
    for name, program in programs.items():
        deps = subprocess.check_output([*linker, program], text=True)
        if "not found" in deps:
            raise RuntimeError(deps)
        results["binaries"][name] = {
            "bytes": program.stat().st_size,
            "dynamic_dependencies": [line.strip().replace(str(WORK), ".phase0").split(" (0x")[0]
                                     for line in deps.splitlines() if line.strip().startswith(("/lib", "linux-"))
                                     or "=>" in line or platform.system() == "Darwin"],
        }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=WORK) as temporary:
        output = Path(temporary) / "sample"
        for mode, paths in CASES.items():
            case = {"inputs_sha256": {path.name: digest(path) for path in paths}, "runs": {}}
            runs = {name: [] for name in programs}
            case["runs"] = runs
            reference = None
            # Prime the OS file cache and validate both programs before measuring fresh processes.
            for name in programs:
                run_once(programs[name], mode, paths, output, 2)
                description = validate(mode, output)
                current = digest(output)
                if reference is not None and reference != current:
                    raise ValueError(f"{mode} differs between Go and Rust")
                reference = current
            case["output"] = {**description, "sha256": reference}
            for pair in range(args.pairs):
                order = tuple(programs) if pair % 2 == 0 else tuple(reversed(programs))
                for name in order:
                    runs[name].append(run_once(programs[name], mode, paths, output, args.repeats))
                    if digest(output) != reference:
                        raise ValueError(f"{name} {mode} output changed during measurement")
            case["summary"] = {name: summary(trials) for name, trials in runs.items()}
            results["cases"][mode] = case
    args.output.write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    for mode, case in results["cases"].items():
        print(mode, json.dumps(case["summary"]))
    print(f"Raw samples written to {args.output}")


if __name__ == "__main__":
    main()
