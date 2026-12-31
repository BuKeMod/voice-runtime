#!/usr/bin/env python3
"""Exercise the compiled server over localhost using the verified speech fixture."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import threading
import io
import json
import os
from pathlib import Path
import platform
import shutil
import signal
import struct
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import wave

from prepare import G2P, MISAKI, MISAKI_FILES, ROOT, WORK, matches

WINDOWS = platform.system() == "Windows"
BINARY = ROOT / "runtime/target/release" / ("voice-runtime.exe" if WINDOWS else "voice-runtime")
EXPECTED_TH = "อุปกรณ์พร้อมใช้งานแล้วครับ อุณหภูมิปัจจุบัน 25 องศาเซลเซียส"


def request(base, endpoint, body=None, content_type=None):
    headers = {"Content-Type": content_type} if content_type else {}
    req = urllib.request.Request(f"{base}{endpoint}", data=body, headers=headers)
    try:
        response = urllib.request.urlopen(req, timeout=35)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        return response.status, response.headers.get_content_type(), response.read()


def stt_fixture():
    source = (WORK / "fixtures/speech.f32").read_bytes()
    wav = io.BytesIO()
    with wave.open(wav, "wb") as audio:
        audio.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
        samples = (max(-32768, min(32767, round(value * 32768))) for value, in struct.iter_unpack("<f", source))
        audio.writeframes(b"".join(struct.pack("<h", sample) for sample in samples))
    return (
        b'--voice\r\nContent-Disposition: form-data; name="model"\r\n\r\ntinyasr-th-lo\r\n'
        b'--voice\r\nContent-Disposition: form-data; name="file"; filename="speech.wav"\r\n'
        b'Content-Type: audio/wav\r\n\r\n' + wav.getvalue() + b"\r\n--voice--\r\n"
    )


def address(process, log_path):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline and process.poll() is None:
        for line in log_path.read_text(encoding="utf-8", errors="replace").splitlines():
            try:
                fields = json.loads(line).get("fields", {})
            except json.JSONDecodeError:
                continue
            if fields.get("message") == "voice runtime listening":
                return "http://" + fields["address"]
        time.sleep(0.05)
    raise RuntimeError("Voice runtime did not start")



@contextmanager
def child_exit(pid):
    """Keep the frontend identity while the server shuts down."""
    if WINDOWS:
        import _winapi
        handle = _winapi.OpenProcess(0x00100000, False, pid)  # SYNCHRONIZE
        try:
            yield
            assert _winapi.WaitForSingleObject(handle, 0) == 0, "Node.js is still running"
        finally:
            _winapi.CloseHandle(handle)
    else:
        os.kill(pid, 0)
        yield
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            pass
        else:
            raise AssertionError("Node.js is still running")

def check_relocated_frontend(parent):
    (parent / "package.json").write_text('{"type":"commonjs"}', encoding="utf-8")
    capy = parent / "extracted/capy"
    for frontend in (G2P, MISAKI):
        shutil.copytree(WORK / "capy" / frontend, capy / frontend)
    for name, digest in MISAKI_FILES.items():
        assert matches(capy / MISAKI / name, digest, git_blob=True), name
    script = parent / "extracted/thai-g2p.mjs"
    shutil.copyfile(ROOT / "scripts/thai-g2p.mjs", script)
    cases = ["สวัสดีครับ", "hello world", "สวัสดีครับhello world", "A" * 501,
             "W " * 240, "unsupported 🚫", "hello world"]
    (capy / "docs/model").mkdir()
    shutil.copyfile(WORK / "capy/docs/model/vocab.json", capy / "docs/model/vocab.json")
    result = subprocess.run(
        [os.environ.get("VOICE_NODE", "node"), script, "--server", capy / "docs"],
        input="".join(json.dumps(t) + "\n" for t in cases).encode(),
        stdout=subprocess.PIPE, check=True, timeout=30,
    )
    ready, *responses = map(json.loads, result.stdout.splitlines())
    assert ready == {"ready": True}
    thai, english, mixed, long_text, long_ids, unsupported, again = (r["ids"] for r in responses)
    assert english == again and english[0] == english[-1] == 0
    vocab = json.loads((capy / "docs/model/vocab.json").read_text(encoding="utf-8"))
    assert english[1:-1] == [vocab[c] for c in "həlˈO wˈɜɹld"]
    assert mixed == thai[:-1] + [vocab[" "]] + english[1:]
    assert long_text is long_ids is unsupported is None


def check_streaming(env, log_path):
    """Exercise real STT and Capy. A second, stalled REST call must not block shutdown."""
    stalled = threading.Event()

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert self.path == "/v1/chat/completions" and payload["stream"]
            if payload["messages"][-1]["content"] == "stall":
                stalled.set()
                self.connection.settimeout(10)
                assert not self.connection.recv(1)
                return
            assert payload["messages"][-1]["content"] == EXPECTED_TH
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            for text, reason in [("Hello, welcome to the demo!", None), (" ทดสอบ", None), ("APIครับ", "stop")]:
                event = {"choices": [{"index": 0, "delta": {"content": text}, "finish_reason": reason}]}
                self.wfile.write(f"data: {json.dumps(event)}\n\n".encode())
            self.wfile.write(b"data: [DONE]\n\n")

    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as fixture:
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        settings = {**env, "VOICE_LLM_PROVIDER": "openai", "VOICE_LLM_MODEL": "fixture",
                    "VOICE_LLM_BASE_URL": f"http://127.0.0.1:{fixture.server_port}/v1"}
        with log_path.open("wb") as log:
            process = subprocess.Popen([BINARY], env=settings, cwd=ROOT, stdout=log, stderr=log,
                                       creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if WINDOWS else 0)
            try:
                base = address(process, log_path)
                subprocess.run([env.get("VOICE_NODE", "node"), ROOT / "scripts/smoke-realtime.mjs",
                                base, WORK / "fixtures/speech.f32", EXPECTED_TH, "stream"], check=True, timeout=60)
                def stall():
                    try:
                        request(base, "/v1/assistant/reply", b'{"transcript":"stall"}', "application/json")
                    except OSError:
                        pass
                threading.Thread(target=stall, daemon=True).start()
                assert stalled.wait(5)
                process.send_signal(signal.CTRL_BREAK_EVENT if WINDOWS else signal.SIGTERM)
                assert process.wait(timeout=8) == 0
                print("Verified real STT, localhost SSE, incremental Capy audio and cancellation on shutdown")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                fixture.shutdown()


def main():
    env = {**{k: v for k, v in os.environ.items() if not k.startswith("VOICE_LLM_")},
           "VOICE_BIND": "127.0.0.1:0", "VOICE_ASSETS": str(WORK),
           "VOICE_G2P_SCRIPT": str(ROOT / "scripts/thai-g2p.mjs"), "RUST_LOG": "info"}
    with tempfile.TemporaryDirectory(dir=WORK) as temp:
        check_relocated_frontend(Path(temp))
        log_path = Path(temp) / "runtime.log"
        frontend_pid = Path(temp) / "frontend.pid"
        frontend_probe = Path(temp) / "frontend.mjs"
        frontend_probe.write_text(
            'import { writeFileSync } from "node:fs";\n'
            f'writeFileSync({json.dumps(str(frontend_pid))}, String(process.pid));\n'
            f'await import({json.dumps((ROOT / "scripts/thai-g2p.mjs").as_uri())});\n',
            encoding="utf-8",
        )
        env["VOICE_G2P_SCRIPT"] = str(frontend_probe)
        startup_failure = subprocess.run(
            [BINARY], cwd=ROOT, env={**env, "VOICE_ASSETS": str(Path(temp) / "missing")},
            capture_output=True, timeout=30,
        )
        assert startup_failure.returncode != 0
        assert b"stt: Could not load" in startup_failure.stdout, startup_failure.stdout
        assert b"voice runtime listening" not in startup_failure.stdout

        with log_path.open("wb") as log:
            process = subprocess.Popen([BINARY], env=env, cwd=ROOT, stdout=log, stderr=log,
                                       creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if WINDOWS else 0)
            try:
                base = address(process, log_path)
                status, content_type, raw = request(base, "/")
                assert (status, content_type) == (200, "text/html") and b"Hold to talk" in raw
                status, _, raw = request(base, "/health")
                assert (status, json.loads(raw)) == (200, {"status": "ok"})
                status, _, raw = request(base, "/v1/models")
                assert status == 200 and [model["id"] for model in json.loads(raw)["data"]] == [
                    "tinyasr-th-lo", "capy-nano-tts"
                ]
                status, _, raw = request(base, "/v1/audio/transcriptions", stt_fixture(),
                                         "multipart/form-data; boundary=voice")
                assert (status, json.loads(raw)["text"]) == (200, EXPECTED_TH), (status, raw)
                reply = json.dumps({"transcript": json.loads(raw)["text"]}).encode()
                status, _, raw = request(base, "/v1/assistant/reply", reply, "application/json")
                assert (status, json.loads(raw)["text"]) == (200, "ได้รับข้อความแล้วครับ")
                for text in [json.loads(raw)["text"], "Hello, how are you?", "ทดสอบ API ครับ"]:
                    speech = json.dumps({"model": "capy-nano-tts", "voice": "clean_male", "input": text}).encode()
                    status, content_type, wav_bytes = request(base, "/v1/audio/speech", speech, "application/json")
                    assert (status, content_type) == (200, "audio/wav"), (status, content_type)
                    with wave.open(io.BytesIO(wav_bytes), "rb") as wav:
                        assert (wav.getnchannels(), wav.getsampwidth(), wav.getframerate()) == (1, 2, 24000)
                        assert wav.getnframes() > 2400 and any(wav.readframes(wav.getnframes()))
                status, _, raw = request(base, "/v1/audio/speech", b"{}", "application/json")
                assert status == 400 and json.loads(raw)["error"]["code"] == "invalid_request"
                subprocess.run([env.get("VOICE_NODE", "node"), ROOT / "scripts/smoke-realtime.mjs",
                                base, WORK / "fixtures/speech.f32", EXPECTED_TH], check=True, timeout=60)
                with child_exit(int(frontend_pid.read_text())):
                    process.send_signal(signal.CTRL_BREAK_EVENT if WINDOWS else signal.SIGTERM)
                    assert process.wait(timeout=15) == 0
                print("Verified assistant UI, localhost health, model list, STT, mock reply, streaming audio, TTS, invalid input, initialization failure, shutdown and Node.js cleanup")
            except Exception:
                print(log_path.read_text(encoding="utf-8", errors="replace"))
                raise
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()

        check_streaming(env, log_path)


if __name__ == "__main__":
    main()
