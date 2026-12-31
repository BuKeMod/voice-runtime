use super::*;
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request},
    response::Response,
    routing::post,
};
use futures_util::StreamExt;
use std::{convert::Infallible, sync::Arc};
use tokio::{
    net::TcpListener,
    sync::{mpsc, oneshot},
    time::timeout,
};
use tower::ServiceExt;

const SSE: &str = "text/event-stream; charset=utf-8";
const JSON: &str = "application/json";
const DONE: &str = "data: [DONE]\n\n";
const STOP: &str =
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";

struct Call {
    headers: HeaderMap,
    payload: Value,
    reply: oneshot::Sender<Response>,
}

async fn fixture(key: &str) -> (OpenAiConfig, mpsc::Receiver<Call>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}/v1/", listener.local_addr().unwrap());
    let (base_url, authorization) = crate::config::endpoint(&root, false, key).unwrap();
    let (tx, rx) = mpsc::channel::<Call>(8);
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move |headers: HeaderMap, Json(payload): Json<Value>| {
            let tx = tx.clone();
            async move {
                let (reply, result) = oneshot::channel();
                tx.send(Call {
                    headers,
                    payload,
                    reply,
                })
                .await
                .unwrap();
                result.await.unwrap_or_default()
            }
        }),
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        OpenAiConfig {
            base_url,
            authorization,
            model: "fixture".into(),
            system_prompt: "prompt".into(),
            stream: true,
            max_tokens: 256,
            max_reply_chars: 500,
            chunk_chars: 80,
            connect_timeout: Duration::from_secs(2),
            first_token_timeout: Duration::from_secs(3),
            idle_timeout: Duration::from_secs(3),
            total_timeout: Duration::from_secs(5),
        },
        rx,
    )
}

fn response(mime: &str, body: impl Into<Body>) -> Response {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .body(body.into())
        .unwrap()
}

fn delta(text: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"choices":[{"index":0,"delta":{"content":text}}]})
    )
}

fn completion(text: &str) -> String {
    json!({"choices":[{"index":0,"message":{"role":"assistant","content":text},"finish_reason":"stop"}]}).to_string()
}

async fn rest(app: Router) -> (u16, Value) {
    let req = Request::post("/v1/assistant/reply")
        .header(header::CONTENT_TYPE, JSON)
        .body(Body::from(r#"{"transcript":"  hello "}"#))
        .unwrap();
    let response = app.oneshot(req).await.unwrap();
    if response.status() == 200 {
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    (
        response.status().as_u16(),
        serde_json::from_slice(&to_bytes(response.into_body(), 32000).await.unwrap()).unwrap(),
    )
}

async fn exchange(app: &Router, rx: &mut mpsc::Receiver<Call>, response: Response) -> (u16, Value) {
    let task = tokio::spawn(rest(app.clone()));
    let call = timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    call.reply.send(response).unwrap();
    task.await.unwrap()
}

fn pipe() -> (mpsc::Sender<Bytes>, Body) {
    let (tx, rx) = mpsc::channel::<Bytes>(4);
    (
        tx,
        Body::from_stream(stream::unfold(rx, |mut rx| async move {
            rx.recv()
                .await
                .map(|bytes| (Ok::<_, Infallible>(bytes), rx))
        })),
    )
}

#[tokio::test]
async fn fragmented_thai_is_delivered_before_completion() {
    let (config, mut rx) = fixture("sentinel").await;
    let client = OpenAi::new(config).unwrap();
    let mut output = client.reply(" hello ");
    let (tx, body) = pipe();
    let send = async {
        let call = rx.recv().await.unwrap();
        assert_eq!(call.headers[header::AUTHORIZATION], "Bearer sentinel");
        assert_eq!(
            call.payload,
            json!({"model":"fixture","stream":true,"max_tokens":256,
            "messages":[{"role":"system","content":"prompt"},{"role":"user","content":"hello"}]})
        );
        call.reply.send(response(SSE, body)).unwrap();
        let first = ": hi\r\n\r\ndata: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\"}}]}\r\n\r\ndata: {\"choices\":\r\ndata: [{\"index\":0,\"delta\":{\"content\":\"ไทย\"}}]}\r\n\r\n";
        for b in first.bytes() {
            tx.send(Bytes::from(vec![b])).await.unwrap();
            tokio::task::yield_now().await;
        }
    };
    let (_, first) = tokio::join!(send, output.next());
    assert_eq!(first.unwrap().unwrap(), "ไทย");
    tx.send(Bytes::from(format!("data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"!\"}},\"finish_reason\":\"stop\"}}]}}\n\ndata: {{\"choices\":[],\"usage\":{{}}}}\n\n{DONE}"))).await.unwrap();
    assert_eq!(output.next().await.unwrap().unwrap(), "!");
    assert!(output.next().await.is_none());
}

#[tokio::test]
async fn json_request_and_rest_limits() {
    let (mut config, mut rx) = fixture("").await;
    config.stream = false;
    let app = crate::assistant_router(OpenAi::new(config).unwrap());
    let task = tokio::spawn(rest(app.clone()));
    let call = rx.recv().await.unwrap();
    assert!(!call.headers.contains_key(header::AUTHORIZATION));
    assert_eq!(call.payload["stream"], false);
    let text = "ก".repeat(500);
    let mut body = completion(&text);
    body.push_str(&" ".repeat(MAX_BODY - body.len()));
    call.reply.send(response(JSON, body.clone())).unwrap();
    assert_eq!(task.await.unwrap(), (200, json!({"text":text})));
    for payload in [
        body + " ",
        completion(&"ก".repeat(501)),
        completion(" "),
        completion("x").replace("stop", "length"),
    ] {
        assert_eq!(
            exchange(&app, &mut rx, response(JSON, payload)).await.0,
            502
        );
    }
}

#[tokio::test]
async fn sse_bounds_and_invalid_completions() {
    let (config, mut rx) = fixture("").await;
    let app = crate::assistant_router(OpenAi::new(config).unwrap());
    let first = delta(&"ก".repeat(500));
    let comment = format!(":{}\n\n", "x".repeat(MAX_EVENT - 3));
    let valid = format!("{comment}{first}{STOP}{DONE}");
    assert_eq!(
        exchange(&app, &mut rx, response(SSE, valid)).await,
        (200, json!({"text":"ก".repeat(500)}))
    );
    for payload in [
        format!(":{comment}{first}{STOP}{DONE}"),
        format!("{first}{}{STOP}{DONE}", delta("y")),
        format!("{first}{STOP}"),
        format!("{first}{DONE}"),
        format!("{STOP}{DONE}"),
        format!("{first}{STOP}{}{DONE}", delta("x")),
        format!("{first}{}{DONE}", STOP.replace("stop", "length")),
        "data: broken\n\n".into(),
        "data: {\"error\":{\"message\":\"sentinel\"}}\n\n".into(),
        format!(
            "data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"tool_calls\":[]}}}}]}}\n\n{first}{STOP}{DONE}"
        ),
    ] {
        let (status, body) = exchange(&app, &mut rx, response(SSE, payload)).await;
        assert_eq!(status, 502);
        assert_eq!(body["error"]["code"], "reply_failed");
        assert!(!body.to_string().contains("sentinel"));
    }
    assert_eq!(
        exchange(&app, &mut rx, response(SSE, vec![255, 10, 10]))
            .await
            .0,
        502
    );
}

#[tokio::test]
async fn upstream_errors_and_redirects_are_never_replayed() {
    let (config, mut rx) = fixture("sentinel").await;
    let app = crate::assistant_router(OpenAi::new(config).unwrap());
    for status in [307, 308, 401, 429, 500, 503] {
        let upstream = Response::builder()
            .status(status)
            .header(header::LOCATION, "/v1/chat/completions")
            .body(Body::from("sentinel"))
            .unwrap();
        let (code, body) = exchange(&app, &mut rx, upstream).await;
        assert_eq!(code, 502);
        assert!(!body.to_string().contains("sentinel"));
        assert!(rx.try_recv().is_err());
    }
}

#[tokio::test]
async fn cancelling_four_stalled_generations_releases_slots_and_connections() {
    let (config, mut rx) = fixture("").await;
    let provider: Arc<dyn LlmProvider> = Arc::new(OpenAi::new(config).unwrap());
    let app = crate::assistant_router(provider.clone());
    let mut streams = Vec::new();
    for _ in 0..4 {
        let mut output = provider.reply("hello");
        let (tx, body) = pipe();
        let send = async {
            rx.recv()
                .await
                .unwrap()
                .reply
                .send(response(SSE, body))
                .unwrap();
            tx.send(delta("x").into()).await.unwrap();
        };
        let (_, first) = tokio::join!(send, output.next());
        assert_eq!(first.unwrap().unwrap(), "x");
        streams.push((output, tx));
    }
    let (status, body) = rest(app.clone()).await;
    assert_eq!(status, 429);
    assert_eq!(body["error"]["code"], "queue_full");
    for (output, tx) in streams {
        drop(output);
        timeout(Duration::from_secs(2), tx.closed()).await.unwrap();
    }
    assert_eq!(
        exchange(&app, &mut rx, response(JSON, completion("ok")))
            .await
            .0,
        200
    );
}

#[tokio::test]
async fn first_token_idle_and_total_deadlines() {
    for phase in ["first", "idle", "total", "headers"] {
        let (mut config, mut rx) = fixture("").await;
        let short = Duration::from_millis(250);
        match phase {
            "idle" => config.idle_timeout = short,
            "total" => config.total_timeout = short,
            _ => config.first_token_timeout = short,
        }
        let app = crate::assistant_router(OpenAi::new(config).unwrap());
        let task = tokio::spawn(rest(app));
        let call = rx.recv().await.unwrap();
        let (tx, body) = pipe();
        if phase != "headers" {
            call.reply.send(response(SSE, body)).unwrap();
            if phase != "first" {
                tx.send(delta("x").into()).await.unwrap();
            }
            for _ in 0..15 {
                if task.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
                let frame = if phase == "total" {
                    delta("y")
                } else {
                    ": heartbeat\n\n".into()
                };
                if tx.send(frame.into()).await.is_err() {
                    break;
                }
            }
        }
        let (status, body) = timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(status, 504);
        assert_eq!(body["error"]["code"], "request_timeout");
    }
}

#[tokio::test]
async fn connect_deadline_covers_stalled_tls_handshake() {
    let (mut config, _rx) = fixture("").await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    config.base_url = crate::config::endpoint(
        &format!("https://{}/v1", listener.local_addr().unwrap()),
        false,
        "",
    )
    .unwrap()
    .0;
    config.connect_timeout = Duration::from_millis(200);
    let app = crate::assistant_router(OpenAi::new(config).unwrap());
    let task = tokio::spawn(rest(app));
    let _socket = timeout(Duration::from_secs(1), listener.accept())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
            .0,
        504
    );
}

#[tokio::test]
async fn rest_disconnect_cancels_upstream_before_first_token() {
    let (config, mut rx) = fixture("").await;
    let app = crate::assistant_router(OpenAi::new(config).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/v1/assistant/reply",
        listener.local_addr().unwrap()
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::builder().no_proxy().build().unwrap();
    let request = tokio::spawn(client.post(url).json(&json!({"transcript":"hi"})).send());
    let call = timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    let (tx, body) = pipe();
    call.reply.send(response(SSE, body)).unwrap();
    tx.send(Bytes::from_static(b": heartbeat\n\n"))
        .await
        .unwrap();
    request.abort();
    let _ = request.await;
    timeout(Duration::from_secs(2), tx.closed()).await.unwrap();
}

mod history;
