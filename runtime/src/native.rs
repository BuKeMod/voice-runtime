use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    ptr::NonNull,
    slice,
    sync::Arc,
};

use serde::Deserialize;

use crate::{ProviderError, SttProvider, TtsProvider};

const MAX_TRANSCRIPT_BYTES: usize = 256 * 1024;
const MAX_SPEECH_SAMPLES: usize = 24_000 * 120;
const MAX_PHONEMES: usize = 512;

type Sink = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> c_int;

unsafe extern "C" {
    fn engine_new(mode: c_int) -> *mut c_void;
    fn engine_load(engine: *mut c_void, model: *const c_char, aux: *const c_char) -> c_int;
    fn engine_free(engine: *mut c_void);
    fn engine_stream_new(engine: *mut c_void) -> *mut c_void;
    fn tinyasr_session_push(session: *mut c_void, samples: *const f32, len: usize)
    -> *const c_char;
    fn tinyasr_session_finish(session: *mut c_void) -> *const c_char;
    fn tinyasr_last_voice(session: *const c_void) -> i64;
    fn tinyasr_session_free(session: *mut c_void);
    fn engine_transcribe(
        engine: *mut c_void,
        samples: *const f32,
        len: usize,
        sink: Sink,
        context: *mut c_void,
        first_output_ns: *mut i64,
    ) -> c_int;
    fn engine_synthesize(
        engine: *mut c_void,
        ids: *mut i64,
        len: usize,
        sink: Sink,
        context: *mut c_void,
        first_output_ns: *mut i64,
    ) -> c_int;
}

struct Engine(NonNull<c_void>);

impl Engine {
    fn load(mode: c_int, model: &Path, auxiliary: &Path) -> Result<Self, String> {
        let path = |path: &Path| {
            CString::new(path.to_str().ok_or("Model paths must be UTF-8")?)
                .map_err(|_| "Model path contains a NUL")
        };
        let model_path = path(model)?;
        let auxiliary_path = path(auxiliary)?;
        let engine =
            Self(NonNull::new(unsafe { engine_new(mode) }).ok_or("Native allocation failed")?);
        // The engine owns its loaded model. Both C strings remain valid for this call.
        if unsafe {
            engine_load(
                engine.0.as_ptr(),
                model_path.as_ptr(),
                auxiliary_path.as_ptr(),
            )
        } == 0
        {
            return Err(format!(
                "Could not load {} with {}",
                model.display(),
                auxiliary.display()
            ));
        }
        Ok(engine)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { engine_free(self.0.as_ptr()) };
    }
}

unsafe extern "C" fn collect_text(context: *mut c_void, data: *const c_void, len: usize) -> c_int {
    // The synchronous callback only borrows the buffer and the native output for this call.
    let output = unsafe { &mut *context.cast::<Vec<u8>>() };
    if len > MAX_TRANSCRIPT_BYTES - output.len() || output.try_reserve(len).is_err() {
        return 0;
    }
    output.extend_from_slice(unsafe { slice::from_raw_parts(data.cast::<u8>(), len) });
    1
}

#[derive(Default)]
struct AudioOutput {
    chunks: Option<tokio::sync::mpsc::Sender<Vec<f32>>>,
    samples: Vec<f32>,
    count: usize,
}

unsafe extern "C" fn collect_audio(
    context: *mut c_void,
    data: *const c_void,
    bytes: usize,
) -> c_int {
    // ONNX Runtime owns an aligned float tensor until this callback returns.
    let output = unsafe { &mut *context.cast::<AudioOutput>() };
    let len = bytes / size_of::<f32>();
    if len > MAX_SPEECH_SAMPLES - output.count || output.samples.try_reserve(len).is_err() {
        return 0;
    }
    let pcm = unsafe { slice::from_raw_parts(data.cast::<f32>(), len) };
    if pcm.iter().any(|v| !v.is_finite()) {
        return 0;
    }
    output.count += len;
    output.samples.extend_from_slice(pcm);
    if let Some(chunks) = &output.chunks {
        return chunks.try_send(std::mem::take(&mut output.samples)).is_ok() as c_int;
    }
    1
}

pub struct TinyAsr(Arc<Engine>);

impl TinyAsr {
    pub fn load(assets: &Path) -> Result<Self, String> {
        Engine::load(
            0,
            &assets.join("th-lo.tzf"),
            &assets.join("silero_vad.onnx"),
        )
        .map(|e| Self(Arc::new(e)))
    }
}

#[derive(Deserialize, Clone)]
struct Word {
    text: String,
    #[serde(default)]
    join: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Change {
    Commit { words: Vec<Word> },
    Replace { words: Vec<Word> },
    Partial { open: Vec<Word>, tail: Vec<Word> },
    Eou,
}

fn append_words(text: &mut String, words: Vec<Word>) {
    for word in words {
        if !text.is_empty() && !word.join {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}

struct LiveAsr {
    session: NonNull<c_void>,
    _model: Arc<Engine>,
    committed: String,
    partial: Vec<Word>,
}

// The C session is exclusively owned and movable. Only the STT worker runs inference.
// Drop frees the private session before releasing its reference to immutable ASR models.
unsafe impl Send for LiveAsr {}
impl Drop for LiveAsr {
    fn drop(&mut self) {
        unsafe { tinyasr_session_free(self.session.as_ptr()) }
    }
}
impl crate::Recognition for LiveAsr {
    fn step(&mut self, samples: &[f32]) -> Result<(String, usize), ProviderError> {
        let session = self.session.as_ptr();
        let raw = unsafe {
            if samples.is_empty() {
                tinyasr_session_finish(session)
            } else {
                tinyasr_session_push(session, samples.as_ptr(), samples.len())
            }
        };
        if raw.is_null() {
            return Err(ProviderError::failed("Streaming STT failed"));
        }
        let changes: Vec<Change> =
            serde_json::from_slice(unsafe { CStr::from_ptr(raw) }.to_bytes())
                .map_err(|_| ProviderError::failed("Invalid STT events"))?;
        for change in changes {
            match change {
                Change::Commit { words } => append_words(&mut self.committed, words),
                Change::Replace { words } => {
                    self.committed.clear();
                    append_words(&mut self.committed, words);
                }
                Change::Partial { mut open, tail } => {
                    open.extend(tail);
                    self.partial = open;
                }
                Change::Eou => {}
            }
        }
        let mut text = self.committed.clone();
        if !samples.is_empty() {
            append_words(&mut text, self.partial.clone());
        }
        Ok((text, unsafe { tinyasr_last_voice(session) } as usize))
    }
}

impl SttProvider for TinyAsr {
    fn begin(&mut self) -> Result<Box<dyn crate::Recognition>, ProviderError> {
        let session = NonNull::new(unsafe { engine_stream_new(self.0.0.as_ptr()) })
            .ok_or_else(|| ProviderError::failed("Cannot create ASR session"))?;
        Ok(Box::new(LiveAsr {
            session,
            _model: self.0.clone(),
            committed: String::new(),
            partial: Vec::new(),
        }))
    }
    fn transcribe(&mut self, samples: &[f32]) -> Result<String, ProviderError> {
        let mut output: Vec<u8> = Vec::new();
        let mut first = -1;
        let ok = unsafe {
            engine_transcribe(
                self.0.0.as_ptr(),
                samples.as_ptr(),
                samples.len(),
                collect_text,
                (&mut output as *mut Vec<u8>).cast(),
                &mut first,
            )
        };
        if ok == 0 {
            return Err(ProviderError::failed("tinyasr inference failed"));
        }
        let mut transcription = String::new();
        for line in output
            .split(|&byte| byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            let words: Vec<Word> = serde_json::from_slice(line)
                .map_err(|error| ProviderError::failed(error.to_string()))?;
            append_words(&mut transcription, words);
        }
        Ok(transcription)
    }
}

struct Phonemizer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

fn phonemizer_command(node: &Path, script: &Path, capy: &Path) -> Command {
    let mut command = Command::new(node);
    command
        .arg(script)
        .arg("--server")
        .arg(capy)
        .env_remove("VOICE_LLM_API_KEY")
        .env_remove("VOICE_LLM_SYSTEM_PROMPT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

impl Phonemizer {
    fn start(node: &Path, script: &Path, capy: &Path) -> Result<Self, String> {
        let mut child = phonemizer_command(node, script, capy)
            .spawn()
            .map_err(|e| format!("Could not start the speech frontend: {e}"))?;
        let input = child.stdin.take().expect("piped child stdin");
        let output = BufReader::new(child.stdout.take().expect("piped child stdout"));
        let mut frontend = Self {
            child,
            input,
            output,
        };
        let ready: Ready = frontend.read()?;
        if !ready.ready {
            return Err("speech frontend did not initialize".into());
        }
        Ok(frontend)
    }

    fn read<T: serde::de::DeserializeOwned>(&mut self) -> Result<T, String> {
        let mut line = Vec::new();
        (&mut self.output)
            .take(8192)
            .read_until(b'\n', &mut line)
            .map_err(|e| format!("Speech frontend response could not be read: {e}"))?;
        if line.last() != Some(&b'\n') {
            return Err(
                "Speech frontend closed its output or returned an oversized response".into(),
            );
        }
        serde_json::from_slice(&line)
            .map_err(|e| format!("Malformed Speech frontend response: {e}"))
    }

    fn ids(&mut self, input: &str) -> Result<Vec<i64>, ProviderError> {
        serde_json::to_writer(&mut self.input, input)
            .map_err(|e| ProviderError::failed(e.to_string()))?;
        self.input
            .write_all(b"\n")
            .and_then(|()| self.input.flush())
            .map_err(|e| ProviderError::failed(e.to_string()))?;
        let reply: Phonemes = self.read().map_err(ProviderError::failed)?;
        let ids = reply.ids.ok_or(ProviderError::InvalidInput(
            "Input could not be phonemized as Thai or English",
        ))?;
        if !(3..=MAX_PHONEMES).contains(&ids.len()) {
            return Err(ProviderError::InvalidInput(
                "Input exceeds the supported phoneme count",
            ));
        }
        if ids.first() != Some(&0)
            || ids.last() != Some(&0)
            || ids.iter().any(|id| !(0..178).contains(id))
        {
            return Err(ProviderError::failed(
                "Speech frontend produced invalid Capy IDs",
            ));
        }
        Ok(ids)
    }
}

impl Drop for Phonemizer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Deserialize)]
struct Ready {
    ready: bool,
}
#[derive(Deserialize)]
struct Phonemes {
    ids: Option<Vec<i64>>,
}

pub struct Capy {
    engine: Engine,
    frontend: Phonemizer,
}

impl Capy {
    pub fn load(assets: &Path, node: &Path, script: &Path) -> Result<Self, String> {
        let docs = assets.join("capy/docs");
        let model = docs.join("model/capy_nano_tts_stream_int8_min_perrow.onnx");
        let voice = docs.join("model/voices/clean_male.bin");
        let engine = Engine::load(1, &model, &voice)?;
        let frontend = Phonemizer::start(node, script, &docs)?;
        Ok(Self { engine, frontend })
    }
}

impl TtsProvider for Capy {
    fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, ProviderError> {
        self.generate(text, AudioOutput::default())
    }
    fn stream(
        &mut self,
        text: &str,
        chunks: tokio::sync::mpsc::Sender<Vec<f32>>,
    ) -> Result<(), ProviderError> {
        self.generate(
            text,
            AudioOutput {
                chunks: Some(chunks),
                ..Default::default()
            },
        )
        .map(|_| ())
    }
}
impl Capy {
    fn generate(&mut self, text: &str, mut output: AudioOutput) -> Result<Vec<f32>, ProviderError> {
        let mut ids = self.frontend.ids(text)?;

        let mut first = -1;
        let ok = unsafe {
            engine_synthesize(
                self.engine.0.as_ptr(),
                ids.as_mut_ptr(),
                ids.len(),
                collect_audio,
                (&mut output as *mut AudioOutput).cast(),
                &mut first,
            )
        };
        if ok == 0 || output.count == 0 {
            return Err(ProviderError::failed(
                "Capy inference failed or returned invalid PCM",
            ));
        }
        Ok(output.samples)
    }
}

#[test]
fn phonemizer_does_not_inherit_llm_secrets() {
    let path = Path::new("unused");
    let command = phonemizer_command(path, path, path);
    for name in ["VOICE_LLM_API_KEY", "VOICE_LLM_SYSTEM_PROMPT"] {
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == name && value.is_none())
        );
    }
}
