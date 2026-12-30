use std::ffi::{CString, c_char, c_int, c_void};
use std::time::Instant;

unsafe extern "C" {
    fn engine_prepare(mode: c_int, input: *const c_char, output: *const c_char) -> *mut c_void;
    fn engine_load(engine: *mut c_void, model: *const c_char, aux: *const c_char) -> c_int;
    fn engine_run(engine: *mut c_void, first_output_ns: *mut i64) -> c_int;
    fn engine_free(engine: *mut c_void);
}

struct Engine(*mut c_void);

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { engine_free(self.0) };
    }
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() != 7 {
        return Err("usage: voice-rust stt|stt-stream|tts MODEL AUX INPUT OUTPUT REPEATS".into());
    }
    let mode = match args[1].to_str() {
        Some("stt") => 0,
        Some("tts") => 1,
        Some("stt-stream") => 2,
        _ => return Err("unknown inference mode".into()),
    };
    let repeats: usize = args[6]
        .to_str()
        .and_then(|text| text.parse().ok())
        .filter(|&value| value > 0)
        .ok_or("REPEATS must be a positive integer")?;
    let paths: Vec<CString> = args[2..6]
        .iter()
        .map(|path| CString::new(path.as_encoded_bytes()))
        .collect::<Result<_, _>>()
        .map_err(|_| "paths cannot contain a NUL byte")?;

    // The native handle is only used on this thread. The bridge copies the output path.
    let handle = unsafe {
        engine_prepare(mode, paths[2].as_ptr(), paths[3].as_ptr())
    };
    if handle.is_null() {
        return Err("input preparation failed".into());
    }
    let engine = Engine(handle);
    let start = Instant::now();
    if unsafe { engine_load(engine.0, paths[0].as_ptr(), paths[1].as_ptr()) } == 0 {
        return Err("model loading failed".into());
    }
    println!("load,{}", start.elapsed().as_nanos());
    for _ in 0..repeats {
        let mut first = -1;
        let start = Instant::now();
        if unsafe { engine_run(engine.0, &mut first) } == 0 {
            return Err("inference failed".into());
        }
        let elapsed = start.elapsed().as_nanos();
        println!("infer,{elapsed},{first}");
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
