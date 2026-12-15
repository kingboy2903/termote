//! A pane's terminal stream: /api/mux/stream over a link stream
//! (server/stream.go). Binary frames carry the terminal's bytes both ways;
//! text frames carry JSON control messages.

use crate::api::{ApiError, Client};
use crate::http::{SERVER_HOST, query};
use async_tungstenite::tungstenite::Message;
use async_tungstenite::tungstenite::client::IntoClientRequest;
use async_tungstenite::tungstenite::http::HeaderValue;
use futures::StreamExt;
use serde_json::json;

/// What the server sends on a stream.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    /// The terminal's output.
    Output(Vec<u8>),
    /// The pane's process ended.
    Exit(i32),
    /// The server could not attach, or failed later.
    Error(String),
    /// The stream ended: the close code (0 when none) and reason.
    Closed(u16, String),
    /// The size the pane is drawn at (herdr): the client draws at that size
    /// unless it drives the size itself.
    Size { cols: u16, rows: u16, driving: bool },
}

impl StreamEvent {
    /// A close after which the app should not reconnect on its own: evicted
    /// by a newer stream (4001), signed out or revoked (1008).
    pub fn is_final(&self) -> bool {
        matches!(self, StreamEvent::Closed(4001 | 1008, _) | StreamEvent::Exit(_))
    }
}

/// What the app sends on a stream.
#[derive(Clone, Debug)]
pub enum StreamInput {
    Bytes(Vec<u8>),
    Resize(u16, u16),
    Visible(bool),
    Close,
}

/// Opens the stream of pane at cols x rows. Returns the sender of input and
/// the receiver of events, plus the future that pumps both, which the
/// caller spawns; it ends when the stream does.
pub async fn open(
    client: &Client,
    pane: &str,
    cols: u16,
    rows: u16,
) -> Result<
    (
        async_channel::Sender<StreamInput>,
        async_channel::Receiver<StreamEvent>,
        futures::future::BoxFuture<'static, ()>,
    ),
    ApiError,
> {
    let token = client.stream_token().await?;
    let q = query(&[
        ("token", &token),
        ("pane", pane),
        ("cols", &cols.clamp(1, 500).to_string()),
        ("rows", &rows.clamp(1, 500).to_string()),
    ]);
    let url = format!("ws://{SERVER_HOST}/api/mux/stream?{q}");
    let mut req = url
        .into_client_request()
        .map_err(|e| ApiError { status: 0, code: None, message: e.to_string() })?;
    let cookie = client.cookie_header().await;
    if !cookie.is_empty() {
        req.headers_mut().insert(
            "Cookie",
            HeaderValue::from_str(&cookie).map_err(|e| ApiError { status: 0, code: None, message: e.to_string() })?,
        );
    }
    req.headers_mut().insert("Sec-Fetch-Site", HeaderValue::from_static("same-origin"));
    let conn = client
        .link()
        .open()
        .await
        .map_err(|e| ApiError { status: 0, code: None, message: e.to_string() })?;
    let (ws, _) = async_tungstenite::client_async(req, conn).await.map_err(|e| {
        use async_tungstenite::tungstenite::Error;
        match e {
            Error::Http(res) => {
                let body = res.body().as_deref().unwrap_or_default();
                let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
                ApiError {
                    status: res.status().as_u16(),
                    code: v.get("code").and_then(|c| c.as_str()).map(str::to_string),
                    message: v
                        .get("error")
                        .and_then(|c| c.as_str())
                        .unwrap_or("the terminal stream was refused")
                        .to_string(),
                }
            }
            e => ApiError { status: 0, code: None, message: e.to_string() },
        }
    })?;
    let (in_tx, in_rx) = async_channel::unbounded::<StreamInput>();
    let (ev_tx, ev_rx) = async_channel::unbounded::<StreamEvent>();
    let pump = async move {
        let (mut sink, mut source) = ws.split();
        let mut in_rx = std::pin::pin!(in_rx);
        let mut closed: Option<StreamEvent> = None;
        loop {
            futures::select! {
                msg = source.next() => match msg {
                    Some(Ok(Message::Binary(b))) => {
                        if ev_tx.send(StreamEvent::Output(b.to_vec())).await.is_err() { break; }
                    }
                    Some(Ok(Message::Text(t))) => {
                        let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap_or_default();
                        let ev = match v.get("type").and_then(|t| t.as_str()) {
                            Some("exit") => Some(StreamEvent::Exit(v.get("code").and_then(|c| c.as_i64()).unwrap_or(0) as i32)),
                            Some("size") => {
                                let n = |k: &str| v.get(k).and_then(|c| c.as_u64()).unwrap_or(0).min(500) as u16;
                                let (cols, rows) = (n("cols"), n("rows"));
                                (cols > 0 && rows > 0).then(|| StreamEvent::Size {
                                    cols,
                                    rows,
                                    driving: v.get("driving").and_then(|d| d.as_bool()).unwrap_or(false),
                                })
                            }
                            Some("error") => Some(StreamEvent::Error(
                                v.get("message").and_then(|m| m.as_str()).unwrap_or("error").to_string(),
                            )),
                            _ => None,
                        };
                        if let Some(ev) = ev {
                            if ev_tx.send(ev).await.is_err() { break; }
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        closed = Some(match frame {
                            Some(f) => StreamEvent::Closed(f.code.into(), f.reason.to_string()),
                            None => StreamEvent::Closed(0, String::new()),
                        });
                        break;
                    }
                    Some(Ok(_)) => {} // ping/pong are answered by tungstenite
                    Some(Err(e)) => { closed = Some(StreamEvent::Closed(0, e.to_string())); break; }
                    None => break,
                },
                input = in_rx.next() => {
                    let msg = match input {
                        Some(StreamInput::Bytes(b)) => Message::Binary(b.into()),
                        Some(StreamInput::Resize(c, r)) => Message::Text(
                            json!({"type": "resize", "cols": c.clamp(1, 500), "rows": r.clamp(1, 500)}).to_string().into(),
                        ),
                        Some(StreamInput::Visible(on)) => Message::Text(json!({"type": "visible", "on": on}).to_string().into()),
                        Some(StreamInput::Close) | None => {
                            let _ = sink.close(None).await;
                            closed = Some(StreamEvent::Closed(1000, String::new()));
                            break;
                        }
                    };
                    if let Err(e) = sink.send(msg).await {
                        closed = Some(StreamEvent::Closed(0, e.to_string()));
                        break;
                    }
                }
            }
        }
        let _ = ev_tx.send(closed.unwrap_or(StreamEvent::Closed(0, String::new()))).await;
    };
    Ok((in_tx, ev_rx, Box::pin(pump)))
}
