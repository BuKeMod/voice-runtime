#!/usr/bin/env python3
"""Fetch pinned sources/assets, verify them and prepare the shared benchmark fixtures."""
import concurrent.futures
import gzip
import hashlib
import json
import os
import platform
from pathlib import Path
import shutil
import struct
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parents[1]
WORK = ROOT / ".phase0"
TINY = "c2e03f26442ab2e4b9e14c3919a85eede2f86d84"
CAPY = "4414c7c32663fb6df4f8bdc202207979560b32ef"
HF = "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239"
ORT = "1.23.2"
ORT_ASSETS = {
    ("Windows", "AMD64"): ("win-x64", "0b38df9af21834e41e73d602d90db5cb06dbd1ca618948b8f1d66d607ac9f3cd"),
    ("Linux", "x86_64"): ("linux-x64", "1fa4dcaef22f6f7d5cd81b28c2800414350c10116f5fdd46a2160082551c5f9b"),
    ("Linux", "aarch64"): ("linux-aarch64", "7c63c73560ed76b1fac6cff8204ffe34fe180e70d6582b5332ec094810241e5c"),
    ("Darwin", "arm64"): ("osx-arm64", "b4d513ab2b26f088c66891dbbc1408166708773d7cc4163de7bdca0e9bbb7856"),
    ("Darwin", "x86_64"): ("osx-x86_64", "d10359e16347b57d9959f7e80a225a5b4a66ed7d7e007274a15cae86836485a6"),
}
ASSETS = {
    "th-lo.tzf.gz": "0293cfe94a3a344c308365e348570427d6436f7bcc737da961d69eedc4c2b7d8",
    "silero_vad.onnx.gz": "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
    "docs/model/capy_nano_tts_stream_int8_min_perrow.onnx": "4e7fd0e39d0f02c5d531dd57c99847c2da1a2354691844a0677cc30bf65490e5",
    "docs/model/voices/clean_male.bin": "6a97c833fa9a38146935c38597c83bfbd5d872ce739bc82173d0e005bc60cdbc",
    "docs/audio/voices/voice1_device.mp3": "1e4b1e338d45751362a3a971fa89d7da0bb6a0f65c8344ea03ae4b3ac58f924c",
    "docs/model/prompt_ids.json": "5d627bb346865c86ad7e4119d0e413429963e2f58038c3166330a93d1cc4f544",
    "docs/model/vocab.json": "73267ab4bc225cd5160cfeff49acd7c5e146cda685e119141ab9aca207618855",
}
G2P = "docs/vendor/makham-g2p/"
MISAKI = "docs/vendor/misaki-js/"
# US English only, verified against Git blob IDs in the pinned Capy tree.
MISAKI_FILES = {
    "LICENSE": "261eeb9e9f8b2b4b0d119366dda99c6fd7d35c64",
    "NOTICE": "074f7b90f6b59e21a2b847b80478a86585fc262e",
    "THIRD_PARTY_NOTICES.md": "49c501fd331815960fa2ff7b07066d230830aceb",
    "data/bart-us.bin": "08c2f914316ea8e1615fae62fd3c7769daac9e82",
    "data/bart-us.json": "71e7d0dd1a3d23b56d098b2f99ba52a408871af0",
    "data/spacy-tokenizer.json": "c3fa14a4cd961d9888ead76da4c05d98f4c743f9",
    "data/tagger.json": "ece3a53839ff6fd167fdd3dd4201cf1e7114a38e",
    "data/us_gold.json": "8ef4bdc43cf8e29a8d259e674f3c3d60e1b0376b",
    "data/us_silver.json": "121ba0c4a4ed40d284a58f9fd1fcaa2003613df0",
    "licenses/spacy.txt": "6cb7810c6ee4ca32c79e68b9f39fbbce2183243a",
    "src/bart.js": "1d2197ce3573ab2a13bcac8f303ca087f7461fff",
    "src/g2p.js": "c89072b25c0efaba8368bdfdfc964c635196e0ea",
    "src/index.js": "700c9cfdc93ba4d2402dcbf6b038b3ba6c246a35",
    "src/lexicon.js": "0a06110924da0787f0ab5fd981c6a18496fa31f5",
    "src/node.js": "1bd323578202193cea94b3f45825f92d6e23111f",
    "src/normalize.js": "26205a2589746e0d7c4f911798d328b4280708ef",
    "src/num2words-en.js": "9b7174d4505abb6fdc08cbf9506313d5fc1c6177",
    "src/tagger.js": "0cbc53f99a42d2ef273adb29c05dae3e67b490aa",
    "src/tokenizer.js": "2cc8a62507a3efc8663c4a73e61426fa9339b09a"
}
CAPY_TEXT = ["LICENSE", "NOTICE.md", "THIRD_PARTY_LICENSES/CC-BY-4.0.txt"] + [
    G2P + name for name in ("LICENSE", "g2p.js", "dict.json", "tokenizer.js", "normalizer.js")
]


def matches(path, digest, git_blob=False):
    if not path.is_file():
        return False
    if git_blob:
        data = path.read_bytes()
        value = hashlib.sha1(f"blob {len(data)}\0".encode() + data).hexdigest()
    else:
        with path.open("rb") as stream:
            value = hashlib.file_digest(stream, "sha256").hexdigest()
    return value == digest


def fetch(url, path, digest=None, git_blob=False):
    if path.is_file() and (digest is None or matches(path, digest, git_blob)):
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    partial = path.with_suffix(path.suffix + ".part")
    try:
        subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location",
                        "--retry", "2", "--max-time", "180", url, "-o", partial], check=True)
        if digest and not matches(partial, digest, git_blob):
            raise ValueError(f"Digest mismatch for {url}")
        partial.replace(path)
    finally:
        partial.unlink(missing_ok=True)


def ort_name():
    machine = (platform.system(), platform.machine())
    if machine not in ORT_ASSETS:
        raise SystemExit(f"No pinned native ONNX Runtime archive for {machine}")
    return f"onnxruntime-{ORT_ASSETS[machine][0]}-{ORT}"


def main():
    name = ort_name()
    if os.sys.argv[1:] == ["--ort-name"]:
        print(name)
        return
    if os.sys.argv[1:]:
        raise SystemExit("usage: prepare.py [--ort-name]")
    jobs = []
    fetch(f"https://api.github.com/repos/dkaraush/tinyasr/git/trees/{TINY}?recursive=true",
          WORK / "tiny-tree.json")
    tree = json.loads((WORK / "tiny-tree.json").read_text())
    if tree.get("truncated") or tree["sha"] != TINY:
        raise ValueError("Unexpected tinyasr tree response")
    for entry in tree["tree"]:
        path = entry["path"]
        if entry["type"] == "blob" and (path.startswith(("src/", "include/"))
                                        or path in ("Cargo.toml", "Cargo.lock", "README.md", "LICENSE")):
            jobs.append((f"https://raw.githubusercontent.com/dkaraush/tinyasr/{TINY}/{path}",
                         WORK / "tiny-lite" / path, entry["sha"], True))

    for path, digest in ASSETS.items():
        if path.endswith(".gz"):
            jobs.append((f"https://huggingface.co/TelegramMessenger/TinyASR/resolve/{HF}/models/{path}",
                         WORK / path, digest))
        else:
            jobs.append((f"https://raw.githubusercontent.com/redeian/capy-nano-tts/{CAPY}/{path}",
                         WORK / "capy" / path, digest))
    for filename, blob in MISAKI_FILES.items():
        jobs.append((f"https://raw.githubusercontent.com/redeian/capy-nano-tts/{CAPY}/{MISAKI}{filename}",
                     WORK / "capy" / MISAKI / filename, blob, True))
    for path in CAPY_TEXT:
        jobs.append((f"https://raw.githubusercontent.com/redeian/capy-nano-tts/{CAPY}/{path}",
                     WORK / "capy" / path))
    jobs.append(("https://raw.githubusercontent.com/snakers4/silero-vad/"
                 "446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4/LICENSE", WORK / "silero-LICENSE"))
    suffix = "zip" if platform.system() == "Windows" else "tgz"
    archive = WORK / "tools" / f"{name}.{suffix}"
    jobs.append((f"https://github.com/microsoft/onnxruntime/releases/download/v{ORT}/{archive.name}",
                 archive, ORT_ASSETS[(platform.system(), platform.machine())][1]))
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as executor:
        list(executor.map(lambda args: fetch(*args), jobs))

    # Keep the upstream ES modules independent of any enclosing Node package.
    for frontend in (G2P, MISAKI):
        (WORK / "capy" / frontend / "package.json").write_text('{"type":"module"}\n', encoding="utf-8")

    for path in ("th-lo.tzf", "silero_vad.onnx"):
        with gzip.open(WORK / f"{path}.gz", "rb") as source, (WORK / path).open("wb") as target:
            shutil.copyfileobj(source, target)

    if suffix == "zip":
        with zipfile.ZipFile(archive) as release:
            release.extractall(WORK / "tools")
    else:
        subprocess.run(["tar", "-xzf", archive, "-C", WORK / "tools"], check=True)
    fixtures = WORK / "fixtures"
    fixtures.mkdir(exist_ok=True)
    source = WORK / "capy" / "docs/audio/voices/voice1_device.mp3"
    subprocess.run(["ffmpeg", "-nostdin", "-y", "-loglevel", "error", "-i", source,
                    "-ar", "16000", "-ac", "1", "-f", "f32le", fixtures / "speech.f32"], check=True)
    prompts = json.loads((WORK / "capy/docs/model/prompt_ids.json").read_text(encoding="utf-8"))
    ids = next(prompt["ids_m"] for prompt in prompts if prompt["key"] == "queue")
    (fixtures / "queue.i64").write_bytes(struct.pack(f"<{len(ids)}q", *ids))
    print("Pinned sources, models, and speech fixtures ready in .phase0")


if __name__ == "__main__":
    main()
