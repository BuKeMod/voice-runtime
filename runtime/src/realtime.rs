use crate::{ConversationPair, audio::OUTPUT_RATE};
use crate::{
    Runtime,
    audio::{INPUT_RATE, MAX_AUDIO_SECS},
};
use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::Response,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout, timeout_at};

const BLOCK: usize = INPUT_RATE as usize / 10;
const CAP: usize = INPUT_RATE as usize * MAX_AUDIO_SECS as usize;
const GAP: Duration = Duration::from_secs(5);

fn allowed(headers: &HeaderMap) -> bool {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else {
        return true;
    };
    origins.next().is_none()
        && headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|host| origin.as_bytes() == format!("http://{host}").as_bytes())
}

pub async fn upgrade(
    State(runtime): State<Arc<Runtime>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    if !allowed(&headers) {
        return Err(StatusCode::FORBIDDEN);
    }
    let permit = runtime
        .sessions
        .clone()
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let mut shutdown = runtime.shutdown.clone();
    Ok(ws
        .max_frame_size(3204)
        .max_message_size(3204)
        .on_upgrade(move |mut socket| async move {
            let _permit = permit;
            tokio::select! {
                _ = shutdown.changed()=>{},
                _ = session(&mut socket,&runtime)=>{},
            }
            let _ = send(&mut socket, Message::Close(None)).await;
        }))
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Start,
    Finish,
    Cancel,
    Played,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    r#type: Action,
    turn: u32,
    stream: Option<bool>,
}
enum Input {
    StreamStart,
    Control(Action),
    Audio(Vec<f32>),
}
enum End {
    Closed,
    Invalid,
    Cancelled,
    Error(&'static str),
}
type ResultOf<T> = Result<T, End>;

async fn send(ws: &mut WebSocket, msg: Message) -> ResultOf<()> {
    timeout(Duration::from_secs(2), ws.send(msg))
        .await
        .map_err(|_| End::Closed)?
        .map_err(|_| End::Closed)
}
async fn event(ws: &mut WebSocket, body: Value) -> ResultOf<()> {
    send(ws, Message::Text(body.to_string().into())).await
}

fn parse(msg: Message) -> ResultOf<(u32, Input)> {
    match msg {
        Message::Text(s) if s.len() <= 1024 => {
            let c: Control = serde_json::from_str(&s).map_err(|_| End::Invalid)?;
            match (c.r#type, c.stream) {
                (Action::Start, Some(true)) => Ok((c.turn, Input::StreamStart)),
                (Action::Start, _) => Ok((c.turn, Input::Control(Action::Start))),
                (action, None) => Ok((c.turn, Input::Control(action))),
                _ => Err(End::Invalid),
            }
        }
        Message::Binary(data) if (6..=3204).contains(&data.len()) && data.len() % 2 == 0 => {
            let id = u32::from_le_bytes(data[..4].try_into().unwrap());
            let samples = data[4..]
                .chunks_exact(2)
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.)
                .collect();
            Ok((id, Input::Audio(samples)))
        }
        _ => Err(End::Invalid),
    }
}

async fn receive(ws: &mut WebSocket, deadline: Instant) -> ResultOf<(u32, Input)> {
    loop {
        if Instant::now() >= deadline {
            return Err(End::Error("timeout"));
        }
        match timeout_at(deadline, ws.recv())
            .await
            .map_err(|_| End::Error("timeout"))?
        {
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
            Some(Ok(Message::Close(_))) => {
                use futures_util::SinkExt;
                let _ = timeout(Duration::from_secs(2), ws.flush()).await;
                return Err(End::Closed);
            }
            None | Some(Err(_)) => return Err(End::Closed),
            Some(Ok(msg)) => return parse(msg),
        }
    }
}

fn commit(history: &mut VecDeque<ConversationPair>, pair: ConversationPair) {
    const MAX_PAIRS: usize = 6;
    const MAX_BYTES: usize = 8 * 1024;
    history.push_back(pair);
    let mut bytes: usize = history
        .iter()
        .map(|p| p.user.len() + p.assistant.len())
        .sum();
    while history.len() > MAX_PAIRS || bytes > MAX_BYTES {
        let oldest = history.pop_front().unwrap();
        bytes -= oldest.user.len() + oldest.assistant.len();
    }
}

async fn session(ws: &mut WebSocket, runtime: &Runtime) -> ResultOf<()> {
    event(ws, json!({"type":"ready"})).await?;
    let mut history = VecDeque::new();
    let mut last = 0;
    loop {
        let idle = Instant::now() + Duration::from_secs(60);
        let (id, incremental) = loop {
            let (id, input) = receive(ws, idle).await?;
            if id > 0 && id <= last {
                continue;
            }
            if id == 0 || !matches!(input, Input::Control(Action::Start) | Input::StreamStart) {
                return Err(End::Invalid);
            }
            break (id, matches!(input, Input::StreamStart));
        };
        last = id;
        event(ws, json!({"type":"started","turn":id})).await?;
        let outcome = Turn::new(id)
            .run(ws, runtime, history.make_contiguous(), incremental)
            .await;
        let terminal = match outcome {
            Ok(pair) => {
                event(ws, json!({"type":"done","turn":id})).await?;
                if let Some(pair) = pair {
                    commit(&mut history, pair);
                }
                continue;
            }
            Err(End::Cancelled) => json!({"type":"cancelled","turn":id}),
            Err(End::Error(code)) => json!({"type":"error","turn":id,"code":code}),
            Err(End::Invalid) => {
                event(ws, json!({"type":"error","turn":id,"code":"protocol"})).await?;
                return Err(End::Invalid);
            }
            Err(e) => return Err(e),
        };
        event(ws, terminal).await?;
    }
}

struct Turn {
    id: u32,
    pending: VecDeque<(Instant, Vec<f32>)>,
    samples: usize,
    finished: bool,
    deadline: Instant,
    gap: Instant,
    playback_until: Instant,
}
impl Turn {
    fn new(id: u32) -> Self {
        let now = Instant::now();
        Self {
            id,
            pending: VecDeque::new(),
            samples: 0,
            finished: false,
            deadline: now + Duration::from_secs(45),
            gap: now + GAP,
            playback_until: now,
        }
    }
    fn accept(&mut self, id: u32, input: Input) -> ResultOf<()> {
        if id == 0 || id > self.id {
            return Err(End::Invalid);
        }
        if id < self.id {
            return Ok(());
        }
        match input {
            Input::Control(Action::Cancel) => return Err(End::Cancelled),
            Input::Control(Action::Finish) => self.finished = true,
            Input::Audio(_) if self.finished => {}
            Input::Audio(block) => {
                if self.pending.len() >= 10 {
                    return Err(End::Error("busy"));
                }
                self.samples += block.len();
                self.finished = block.len() < BLOCK || self.samples == CAP;
                self.pending.push_back((Instant::now(), block));
                self.gap = Instant::now() + GAP;
            }
            _ => return Err(End::Invalid),
        }
        Ok(())
    }
    async fn read(&mut self, ws: &mut WebSocket) -> ResultOf<()> {
        let until = if self.finished {
            self.deadline
        } else {
            self.gap.min(self.deadline)
        };
        let (id, input) = receive(ws, until).await?;
        self.accept(id, input)
    }
    async fn send_pcm(&mut self, ws: &mut WebSocket, samples: Vec<f32>) -> ResultOf<()> {
        let pcm = crate::audio::encode_speech(samples, false).map_err(|_| End::Error("audio"))?;
        const SECOND: usize = OUTPUT_RATE as usize * 2;
        for frame in pcm.chunks(SECOND) {
            let duration = Duration::from_secs_f64(frame.len() as f64 / SECOND as f64);
            let due = self.playback_until + duration - Duration::from_secs(3);
            while Instant::now() < due {
                tokio::select! {
                    biased;
                    read = self.read(ws) => read?,
                    _ = tokio::time::sleep_until(due) => break,
                }
            }
            if Instant::now() >= self.deadline {
                return Err(End::Error("timeout"));
            }
            let mut data = self.id.to_le_bytes().to_vec();
            data.extend(frame);
            send(ws, Message::Binary(data.into())).await?;
            self.playback_until = self.playback_until.max(Instant::now()) + duration;
        }
        Ok(())
    }

    async fn speak(&mut self, ws: &mut WebSocket, runtime: &Runtime, text: String) -> ResultOf<()> {
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let job = runtime.tts.submit(crate::TtsJob::Live(text, tx));
        tokio::pin!(job);
        let mut complete = false;
        let mut drained = false;
        let mut sent = false;
        while !complete || !drained {
            tokio::select! {
                biased;
                read = self.read(ws) => read?,
                result = &mut job, if !complete => {
                    result.map_err(submit_error)?;
                    complete = true;
                }
                chunk = rx.recv(), if !drained => {
                    let Some(samples) = chunk else {
                        drained = true;
                        continue;
                    };
                    self.send_pcm(ws, samples).await?;
                    sent = true;
                }
            }
        }
        if !sent {
            return Err(End::Error("audio"));
        }
        Ok(())
    }

    async fn answer(
        &mut self,
        ws: &mut WebSocket,
        runtime: &Runtime,
        history: &[ConversationPair],
        transcript: &str,
        incremental: bool,
    ) -> ResultOf<String> {
        let total = Instant::now() + runtime.llm.total_timeout();
        let mut budget = runtime.limits.request_timeout;
        let mut stream = runtime.llm.reply_with_history(history, transcript);
        let mut reply = String::new();
        let mut offset = 0;
        let mut spoken = false;
        loop {
            self.deadline = total;
            let next = loop {
                tokio::select! {
                    biased;
                    read = self.read(ws) => read?,
                    next = stream.next() => break next,
                }
            };
            let done = next.is_none();
            if let Some(fragment) = next {
                reply.push_str(&fragment.map_err(|error| {
                    End::Error(match error {
                        crate::ReplyError::Busy => "busy",
                        crate::ReplyError::Timeout => "timeout",
                        crate::ReplyError::Failed => "reply",
                    })
                })?);
            }
            if incremental {
                while let Some(len) =
                    crate::chunk::boundary(&reply[offset..], runtime.llm.chunk_chars(), done)
                        .map_err(|_| End::Error("audio"))?
                {
                    let part = &reply[offset..offset + len];
                    offset += len;
                    event(ws, json!({"type":"reply_delta","turn":self.id,"text":part})).await?;
                    let text = crate::chunk::spoken(part);
                    if text.is_empty() {
                        continue;
                    }
                    if !crate::http::valid_speech(&text) {
                        return Err(End::Error("audio"));
                    }
                    let start = Instant::now();
                    self.deadline = start + budget;
                    if !done {
                        self.deadline = self.deadline.min(total);
                    }
                    self.speak(ws, runtime, text).await?;
                    budget = budget
                        .checked_sub(start.elapsed())
                        .ok_or(End::Error("timeout"))?;
                    spoken = true;
                }
            }
            if done {
                break;
            }
        }
        event(ws, json!({"type":"reply","turn":self.id,"text":reply})).await?;
        if !incremental {
            self.deadline = Instant::now() + budget;
            self.speak(ws, runtime, reply.clone()).await?;
        } else if !spoken {
            return Err(End::Error("audio"));
        }
        self.finish_playback(ws).await?;
        Ok(reply)
    }

    async fn finish_playback(&mut self, ws: &mut WebSocket) -> ResultOf<()> {
        event(ws, json!({"type":"audio_end","turn":self.id})).await?;
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let (id, input) = receive(ws, until).await?;
            if id == self.id && matches!(input, Input::Control(Action::Played)) {
                return Ok(());
            }
            self.accept(id, input)?;
        }
    }

    async fn run(
        &mut self,
        ws: &mut WebSocket,
        runtime: &Runtime,
        history: &[ConversationPair],
        incremental: bool,
    ) -> ResultOf<Option<ConversationPair>> {
        let mut state = None;
        let mut processed = 0;
        let mut max_queue_ms = 0;
        let mut previous = String::new();
        loop {
            while !self.finished && self.pending.is_empty() {
                self.read(ws).await?
            }
            let block = match self.pending.pop_front() {
                Some((queued, pcm)) => {
                    max_queue_ms = max_queue_ms.max(queued.elapsed().as_millis() as u64);
                    pcm
                }
                None => Vec::new(),
            };
            let flush = block.is_empty();
            if flush {
                event(
                    ws,
                    json!({"type":"endpoint","turn":self.id,"maxQueueMs":max_queue_ms}),
                )
                .await?;
                if processed == 0 {
                    event(ws, json!({"type":"final","turn":self.id,"text":""})).await?;
                    return Ok(None);
                }
            }
            processed += block.len();
            let job = timeout(
                runtime.limits.request_timeout,
                runtime.stt.submit(crate::SttJob::Live(state.take(), block)),
            );
            tokio::pin!(job);
            let update = loop {
                tokio::select! {
                    result = &mut job => break result.map_err(|_| End::Error("timeout"))?.map_err(submit_error)?,
                    read = self.read(ws) => read?,
                }
            };
            if flush {
                let text = if update.last_voice == 0 {
                    String::new()
                } else {
                    update.text
                };
                event(ws, json!({"type":"final","turn":self.id,"text":text})).await?;
                let transcript = text.trim();
                if transcript.chars().count() > crate::assistant::MAX_TRANSCRIPT_CHARS {
                    return Err(End::Error("reply"));
                }
                if !transcript.is_empty() {
                    self.finished = true;
                    let reply = self
                        .answer(ws, runtime, history, transcript, incremental)
                        .await?;
                    return Ok(Some(ConversationPair {
                        user: transcript.to_owned(),
                        assistant: reply,
                    }));
                }
                return Ok(None);
            }
            if endpoint(processed, update.last_voice) {
                self.finished = true;
                self.pending.clear();
            }
            if update.text != previous && update.last_voice > 0 && self.pending.is_empty() {
                event(
                    ws,
                    json!({"type":"partial","turn":self.id,"text":update.text}),
                )
                .await?;
                previous = update.text;
            }
            state = update.session;
        }
    }
}

fn endpoint(processed: usize, last_voice: usize) -> bool {
    // Only fully evaluated 40 ms frames count toward the 800 ms pause.
    last_voice > 0 && processed / 640 >= last_voice / 640 + 20
}

fn submit_error(e: crate::worker::SubmitError) -> End {
    match e {
        crate::worker::SubmitError::Full => End::Error("busy"),
        _ => End::Error("provider"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origin_and_wire_limits() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "localhost:8080".parse().unwrap());
        assert!(allowed(&h));
        h.insert(header::ORIGIN, "http://localhost:8080".parse().unwrap());
        assert!(allowed(&h));
        h.insert(header::ORIGIN, "http://other".parse().unwrap());
        assert!(!allowed(&h));
        for n in [0, 4, 7, 3206] {
            assert!(parse(Message::Binary(vec![0; n].into())).is_err());
        }
        assert!(parse(Message::Binary(vec![0; 3204].into())).is_ok());
        assert!(parse(Message::Text("x".repeat(1025).into())).is_err());
    }
    #[test]
    fn pauses_require_speech() {
        assert!(!endpoint(CAP, 0));
        assert!(!endpoint(640 + 12799, 640));
        assert!(endpoint(640 + 12800, 640));
        assert!(!endpoint(640 + 12800, 12800));
    }
    #[test]
    fn duration_cap_and_short_tail() {
        for (blocks, tail) in [(300, 0), (2, 45)] {
            let mut t = Turn::new(1);
            for _ in 0..blocks {
                assert!(!t.finished);
                assert!(t.accept(1, Input::Audio(vec![0.; BLOCK])).is_ok());
                t.pending.pop_front();
            }
            if tail > 0 {
                assert!(t.accept(1, Input::Audio(vec![0.; tail])).is_ok());
            }
            assert!(t.finished);
            assert!(t.accept(1, Input::Audio(vec![0.; BLOCK])).is_ok());
            assert_eq!(t.samples, blocks * BLOCK + tail);
        }
    }
    #[test]
    fn lifecycle() {
        let mut t = Turn::new(2);
        assert!(t.accept(1, Input::Audio(vec![0.; BLOCK])).is_ok());
        assert_eq!(t.samples, 0);
        assert!(matches!(
            t.accept(2, Input::Control(Action::Played)),
            Err(End::Invalid)
        ));
        for _ in 0..10 {
            assert!(t.accept(2, Input::Audio(vec![0.; BLOCK])).is_ok());
        }
        assert!(matches!(
            t.accept(2, Input::Audio(vec![0.; BLOCK])),
            Err(End::Error("busy"))
        ));
        assert!(matches!(
            t.accept(2, Input::Control(Action::Cancel)),
            Err(End::Cancelled)
        ));
    }
}
