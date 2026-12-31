use std::{sync::mpsc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};
use voice_runtime::{Limits, ProviderError, Recognition, SttProvider, TtsProvider};

struct Speech;
impl SttProvider for Speech {
    fn transcribe(&mut self, _: &[f32]) -> Result<String, ProviderError> {
        unreachable!()
    }
    fn begin(&mut self) -> Result<Box<dyn Recognition>, ProviderError> {
        Ok(Box::new(Speech))
    }
}
impl Recognition for Speech {
    fn step(&mut self, _: &[f32]) -> Result<(String, usize), ProviderError> {
        Ok(("hello".into(), 640))
    }
}
struct Gated(mpsc::Receiver<()>);
impl TtsProvider for Gated {
    fn synthesize(&mut self, _: &str) -> Result<Vec<f32>, ProviderError> {
        unreachable!()
    }
    fn stream(
        &mut self,
        _: &str,
        chunks: tokio::sync::mpsc::Sender<Vec<f32>>,
    ) -> Result<(), ProviderError> {
        chunks.try_send(vec![0.5]).unwrap();
        self.0.recv_timeout(Duration::from_secs(4)).unwrap();
        let _ = chunks.try_send(vec![-0.5]);
        Ok(())
    }
}

type Socket = WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;
async fn next(ws: &mut Socket) -> Message {
    timeout(Duration::from_secs(3), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}
async fn expect(ws: &mut Socket, kind: &str) {
    let msg: Value = serde_json::from_str(next(ws).await.to_text().unwrap()).unwrap();
    assert_eq!(msg["type"], kind, "{msg}");
}
async fn control(ws: &mut Socket, kind: &str, turn: u32) {
    ws.send(Message::text(json!({"type":kind,"turn":turn}).to_string()))
        .await
        .unwrap();
}

#[tokio::test]
async fn streaming_cancellation_admission_and_shutdown() {
    let (gate, rx) = mpsc::channel();
    let (app, workers) =
        voice_runtime::start(Limits::default(), || Ok(Speech), move || Ok(Gated(rx)))
            .await
            .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/v1/realtime", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut foreign = url.clone().into_client_request().unwrap();
    foreign
        .headers_mut()
        .insert("Origin", "http://other".parse().unwrap());
    assert!(
        matches!(connect_async(foreign).await,Err(tokio_tungstenite::tungstenite::Error::Http(res)) if res.status()==403)
    );
    let (mut ws, _) = connect_async(&url).await.unwrap();
    expect(&mut ws, "ready").await;
    let mut peers = vec![];
    for _ in 0..3 {
        peers.push(connect_async(&url).await.unwrap().0);
    }
    assert!(
        matches!(connect_async(&url).await,Err(tokio_tungstenite::tungstenite::Error::Http(res)) if res.status()==503)
    );
    for turn in 1u32..=3 {
        control(&mut ws, "start", turn).await;
        expect(&mut ws, "started").await;
        let mut block = turn.to_le_bytes().to_vec();
        block.extend([0; 2]);
        ws.send(Message::binary(block)).await.unwrap();
        for kind in ["partial", "endpoint", "final", "reply"] {
            expect(&mut ws, kind).await;
        }
        let first = next(&mut ws).await.into_data();
        assert_eq!(&first[..4], turn.to_le_bytes());
        assert_eq!(&first[4..], 16384i16.to_le_bytes());
        if turn == 1 {
            control(&mut ws, "cancel", turn).await;
            expect(&mut ws, "cancelled").await;
            gate.send(()).unwrap();
            continue;
        }
        // The worker cannot finish synthesis until the client receives its first PCM.
        gate.send(()).unwrap();
        assert_eq!(
            &next(&mut ws).await.into_data()[4..],
            (-16384i16).to_le_bytes()
        );
        expect(&mut ws, "audio_end").await;
        if turn == 2 {
            control(&mut ws, "cancel", turn).await;
            expect(&mut ws, "cancelled").await;
        } else {
            control(&mut ws, "played", turn).await;
            expect(&mut ws, "done").await;
        }
    }
    control(&mut ws, "start", 4).await;
    expect(&mut ws, "started").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(6)).await;
    tokio::time::resume();
    expect(&mut ws, "error").await;
    control(&mut ws, "start", 5).await;
    expect(&mut ws, "started").await;
    ws.send(Message::binary(vec![1; 7])).await.unwrap();
    expect(&mut ws, "error").await;
    assert!(next(&mut ws).await.is_close());
    server.abort();
    let _ = server.await;
    timeout(Duration::from_secs(3), workers.join())
        .await
        .unwrap()
        .unwrap();
    expect(&mut peers[0], "ready").await;
    assert!(next(&mut peers[0]).await.is_close());
}
