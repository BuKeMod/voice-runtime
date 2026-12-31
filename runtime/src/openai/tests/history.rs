use super::*;
use crate::{Limits, ProviderError, Recognition, SttProvider, TtsProvider};
use futures_util::SinkExt;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

struct Speech(String);
impl SttProvider for Speech {
    fn transcribe(&mut self, _: &[f32]) -> Result<String, ProviderError> {
        unreachable!()
    }
    fn begin(&mut self) -> Result<Box<dyn Recognition>, ProviderError> {
        Ok(Box::new(Speech(String::new())))
    }
}
impl Recognition for Speech {
    fn step(&mut self, block: &[f32]) -> Result<(String, usize), ProviderError> {
        if let Some(sample) = block.first() {
            self.0 = match (sample * 32768.) as u32 {
                99 => "ก".repeat(2730),
                100 => "x".repeat(4001),
                n => format!("  user{n}  "),
            };
        }
        Ok((self.0.clone(), 640))
    }
}
impl TtsProvider for Speech {
    fn synthesize(&mut self, _: &str) -> Result<Vec<f32>, ProviderError> {
        unreachable!()
    }
    fn stream(&mut self, text: &str, chunks: mpsc::Sender<Vec<f32>>) -> Result<(), ProviderError> {
        if text == "fail speech" {
            return Err(ProviderError::failed("fixture"));
        }
        let samples = if text == "ทดสอบการเล่นเสียงที่ยาวมาก"
        {
            4 * 24000
        } else {
            1
        };
        chunks
            .try_send(vec![0.5; samples])
            .map_err(|_| ProviderError::failed("closed"))?;
        Ok(())
    }
}

struct Peer {
    ws: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    turn: u32,
}

impl Peer {
    async fn connect(url: &str) -> Self {
        let (ws, _) = connect_async(url).await.unwrap();
        let mut peer = Self { ws, turn: 0 };
        peer.expect("ready").await;
        peer
    }

    async fn expect(&mut self, kind: &str) -> Value {
        let msg = self.ws.next().await.unwrap().unwrap();
        let event: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
        assert_eq!(event["type"], kind);
        if self.turn != 0 {
            assert_eq!(event["turn"], self.turn);
        }
        event
    }

    async fn control(&mut self, kind: &str, turn: u32) {
        self.ws
            .send(Message::text(json!({"type":kind,"turn":turn}).to_string()))
            .await
            .unwrap();
    }

    async fn start(&mut self, sample: u16) {
        self.begin(sample, false).await;
    }

    async fn begin(&mut self, sample: u16, stream: bool) {
        self.turn += 1;
        if stream {
            self.ws
                .send(Message::text(
                    json!({"type":"start","turn":self.turn,"stream":true}).to_string(),
                ))
                .await
                .unwrap();
        } else {
            self.control("start", self.turn).await;
        }
        self.expect("started").await;
        if sample == 0 {
            self.control("finish", self.turn).await;
        } else {
            let mut block = self.turn.to_le_bytes().to_vec();
            block.extend(sample.to_le_bytes());
            self.ws.send(Message::binary(block)).await.unwrap();
            self.expect("partial").await;
        }
        self.expect("endpoint").await;
        self.expect("final").await;
    }

    async fn generate(
        &mut self,
        rx: &mut mpsc::Receiver<Call>,
        sample: u16,
        answer: &str,
    ) -> Value {
        self.start(sample).await;
        let call = rx.recv().await.unwrap();
        call.reply.send(response(JSON, completion(answer))).unwrap();
        self.expect("reply").await;
        if answer == "fail speech" {
            self.expect("error").await;
        } else {
            assert!(self.ws.next().await.unwrap().unwrap().is_binary());
            self.expect("audio_end").await;
        }
        call.payload["messages"].clone()
    }

    async fn played(&mut self) {
        self.control("played", self.turn).await;
        self.expect("done").await;
    }
}

fn messages(history: &[(&str, &str)], current: &str) -> Value {
    let mut expected = vec![json!({"role":"system","content":"custom prompt"})];
    for (user, assistant) in history {
        expected.push(json!({"role":"user","content":user}));
        expected.push(json!({"role":"assistant","content":assistant}));
    }
    expected.push(json!({"role":"user","content":current}));
    Value::Array(expected)
}

#[tokio::test]
async fn session_history_on_the_wire() {
    timeout(Duration::from_secs(15), exercise_sessions())
        .await
        .unwrap();
}

async fn exercise_sessions() {
    let (mut config, mut rx) = fixture("").await;
    config.system_prompt = "custom prompt".into();
    let provider: Arc<dyn LlmProvider> = Arc::new(OpenAi::new(config).unwrap());
    let (app, workers) = crate::start_with_llm(
        Limits::default(),
        || Ok(Speech(String::new())),
        || Ok(Speech(String::new())),
        provider.clone(),
    )
    .await
    .unwrap();
    let rest_app = crate::assistant_router(provider);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut a = Peer::connect(&url).await;
    let mut b = Peer::connect(&url).await;
    assert_eq!(a.generate(&mut rx, 1, "one").await, messages(&[], "user1"));
    a.played().await;
    assert_eq!(b.generate(&mut rx, 2, "two").await, messages(&[], "user2"));
    b.played().await;

    let prior = [("user1", "one")];
    assert_eq!(
        a.generate(&mut rx, 3, "cancelled").await,
        messages(&prior, "user3")
    );
    a.control("played", 1).await;
    a.control("cancel", 2).await;
    a.expect("cancelled").await;
    a.control("played", 2).await;
    a.start(0).await;
    a.expect("done").await;
    a.start(100).await;
    a.expect("error").await;
    a.start(4).await;
    let failed = rx.recv().await.unwrap();
    assert_eq!(failed.payload["messages"], messages(&prior, "user4"));
    failed.reply.send(response(JSON, "invalid")).unwrap();
    a.expect("error").await;
    assert_eq!(
        a.generate(&mut rx, 5, "fail speech").await,
        messages(&prior, "user5")
    );
    assert_eq!(
        a.generate(&mut rx, 6, "unacknowledged").await,
        messages(&prior, "user6")
    );
    a.ws.close(None).await.unwrap();
    let mut fresh = Peer::connect(&url).await;
    assert_eq!(
        fresh.generate(&mut rx, 1, "one").await,
        messages(&[], "user1")
    );
    fresh.played().await;
    assert_eq!(
        b.generate(&mut rx, 3, "three").await,
        messages(&[("user2", "two")], "user3")
    );
    b.played().await;

    for _ in 0..2 {
        let task = tokio::spawn(rest(rest_app.clone()));
        let call = rx.recv().await.unwrap();
        assert_eq!(call.payload["messages"], messages(&[], "hello"));
        call.reply.send(response(JSON, completion("rest"))).unwrap();
        assert_eq!(task.await.unwrap().0, 200);
    }

    for n in 2..=7 {
        fresh.generate(&mut rx, n, &n.to_string()).await;
        fresh.played().await;
    }
    let six = [
        ("user2", "2"),
        ("user3", "3"),
        ("user4", "4"),
        ("user5", "5"),
        ("user6", "6"),
        ("user7", "7"),
    ];
    let thai = "ก".repeat(2730);
    assert_eq!(
        fresh.generate(&mut rx, 99, "ab").await,
        messages(&six, &thai)
    );
    fresh.played().await;
    // 8190 UTF-8 bytes + 2 fits exactly. One more byte clears even the newest pair.
    assert_eq!(
        fresh.generate(&mut rx, 99, "abc").await,
        messages(&[(&thai, "ab")], &thai)
    );
    fresh.played().await;
    assert_eq!(
        fresh.generate(&mut rx, 8, "eight").await,
        messages(&[], "user8")
    );
    fresh.played().await;
    drop((a, b, fresh));
    server.abort();
    let _ = server.await;
    workers.join().await.unwrap();
}

const FIRST: &str = "สวัสดีครับวันนี้อากาศดีมาก!";
const TAIL: &str = " Thank you ขอบคุณครับ";

struct Timed(OpenAi, mpsc::Sender<Instant>);
impl LlmProvider for Timed {
    fn reply<'a>(&'a self, transcript: &'a str) -> crate::ReplyStream<'a> {
        self.reply_with_history(&[], transcript)
    }
    fn reply_with_history<'a>(
        &'a self,
        history: &'a [crate::ConversationPair],
        transcript: &'a str,
    ) -> crate::ReplyStream<'a> {
        Box::pin(
            self.0
                .reply_with_history(history, transcript)
                .inspect_ok(|_| {
                    let _ = self.1.try_send(Instant::now());
                }),
        )
    }
}

#[tokio::test]
#[ignore = "requires prepared local Capy assets and Node"]
async fn capy_before_completion() {
    timeout(Duration::from_secs(60), streaming(true))
        .await
        .unwrap();
}

#[tokio::test]
async fn ordered_streaming_and_rollback() {
    timeout(Duration::from_secs(15), streaming(false))
        .await
        .unwrap();
}

async fn streaming(real: bool) {
    let (mut config, mut rx) = fixture("").await;
    config.system_prompt = "custom prompt".into();
    config.idle_timeout = if real {
        Duration::from_secs(10)
    } else {
        Duration::from_millis(500)
    };
    config.total_timeout = Duration::from_secs(45);
    let (clock, mut token) = mpsc::channel(1);
    let provider: Arc<dyn LlmProvider> = Arc::new(Timed(OpenAi::new(config).unwrap(), clock));
    let stt = || Ok(Speech(String::new()));
    let (app, workers) = if real {
        crate::start_with_llm(
            Limits::default(),
            stt,
            || {
                let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap();
                crate::Capy::load(
                    &root.join(".phase0"),
                    std::path::Path::new("node"),
                    &root.join("scripts/thai-g2p.mjs"),
                )
            },
            provider,
        )
        .await
        .unwrap()
    } else {
        crate::start_with_llm(
            Limits::default(),
            stt,
            || Ok(Speech(String::new())),
            provider,
        )
        .await
        .unwrap()
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut peer = Peer::connect(&url).await;
    peer.begin(1, true).await;
    let start = Instant::now();
    let (tx, body) = pipe();
    rx.recv()
        .await
        .unwrap()
        .reply
        .send(response(SSE, body))
        .unwrap();
    for c in FIRST.chars() {
        tx.send(delta(&c.to_string()).into()).await.unwrap();
    }
    let first_token = token.recv().await.unwrap().duration_since(start);
    assert_eq!(peer.expect("reply_delta").await["text"], FIRST);
    let first = peer.ws.next().await.unwrap().unwrap().into_data();
    assert_eq!(first[..4], 1u32.to_le_bytes());
    assert!(first.len() > 4);
    if real {
        eprintln!(
            "final to first parsed text delta: {first_token:?}, final to first PCM: {:?}",
            start.elapsed()
        );
    }
    // Only now can generation complete.
    tx.send(format!("{}{STOP}{DONE}", delta(TAIL)).into())
        .await
        .unwrap();
    let full = format!("{FIRST}{TAIL}");
    let mut tail = false;
    let mut tail_audio = false;
    loop {
        let frame = peer.ws.next().await.unwrap().unwrap();
        if frame.is_binary() {
            assert_eq!(frame.into_data()[..4], 1u32.to_le_bytes());
            tail_audio |= tail;
            continue;
        }
        let event: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        if event["type"] == "reply" {
            assert_eq!(event["text"], full);
            assert!(tail_audio);
            break;
        }
        assert!(!tail);
        assert_eq!(event["type"], "reply_delta");
        assert_eq!(event["text"], TAIL);
        tail = true;
    }
    peer.expect("audio_end").await;
    peer.played().await;
    for scenario in ["unsupported", "cancel", "malformed", "unbroken"] {
        peer.begin(2, true).await;
        let call = rx.recv().await.unwrap();
        assert_eq!(
            call.payload["messages"],
            messages(&[("user1", &full)], "user2")
        );
        let (tx, body) = pipe();
        call.reply.send(response(SSE, body)).unwrap();
        if scenario == "unsupported" {
            tx.send(format!("{}{STOP}{DONE}", delta("ภาษาไทย 🚫")).into())
                .await
                .unwrap();
            assert_eq!(peer.expect("reply_delta").await["text"], "ภาษาไทย 🚫");
            peer.expect("error").await;
            if real {
                break;
            }
        } else if scenario == "unbroken" {
            tx.send(delta(&"x".repeat(110)).into()).await.unwrap();
            peer.expect("error").await;
        } else {
            tx.send(delta(FIRST).into()).await.unwrap();
            peer.expect("reply_delta").await;
            assert!(peer.ws.next().await.unwrap().unwrap().is_binary());
            if scenario == "cancel" {
                peer.control("cancel", peer.turn).await;
                peer.expect("cancelled").await;
            } else {
                tx.send(Bytes::from_static(b"data: invalid\n\n"))
                    .await
                    .unwrap();
                peer.expect("error").await;
            }
            tx.closed().await;
        }
    }
    if !real {
        // A fast worker produces four seconds in one callback. The fourth frame
        // must wait for playback capacity, with cancellation still responsive.
        for cancel in [false, true] {
            peer.begin(3, true).await;
            let call = rx.recv().await.unwrap();
            let (tx, body) = pipe();
            call.reply.send(response(SSE, body)).unwrap();
            let started = Instant::now();
            tx.send(format!("{}{STOP}{DONE}", delta("ทดสอบการเล่นเสียงที่ยาวมาก!")).into())
                .await
                .unwrap();
            peer.expect("reply_delta").await;
            for _ in 0..3 {
                assert_eq!(peer.ws.next().await.unwrap().unwrap().len(), 48004);
            }
            if cancel {
                peer.control("cancel", peer.turn).await;
                peer.expect("cancelled").await;
            } else {
                assert_eq!(peer.ws.next().await.unwrap().unwrap().len(), 48004);
                assert!(started.elapsed() >= Duration::from_secs(1));
                peer.expect("reply").await;
                peer.expect("audio_end").await;
                peer.played().await;
            }
        }
    }
    drop(peer);
    server.abort();
    let _ = server.await;
    workers.join().await.unwrap();
}
