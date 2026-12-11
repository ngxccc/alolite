use anyhow::{anyhow, bail, Result};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::{COOKIE, ORIGIN, USER_AGENT};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use super::engine::{WsConfig, WsEvent, WsFrameOutcome, WsProtocolEngine, WsQueueState, WsSend};
use super::ws_trace;
use crate::clock::now_ms;
use crate::session::{redact_url, truncate, Session};

const UA: &str = crate::protocol::session::ZALO_UA;
const WS_EVENT_CHANNEL_CAPACITY: usize = 256;

/// Applies ±25% deterministic-free jitter to reconnect backoff to avoid synchronized reconnect bursts.
fn jittered_backoff(backoff: Duration, seed: u64) -> Duration {
    let base_ms = backoff.as_millis().min(u128::from(u64::MAX)) as u64;
    if base_ms <= 1 {
        return backoff;
    }
    // SplitMix64 finalizer over timestamp/counter seed -> [750, 1250] permille.
    let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    let factor_permille = 750 + (x % 501);
    Duration::from_millis((base_ms.saturating_mul(factor_permille) / 1000).max(1))
}

fn ws_liveness_timeout(config: &WsConfig) -> Duration {
    config
        .ping_interval
        .saturating_mul(2)
        .saturating_add(config.send_timeout)
}

async fn wait_ws_cancelled(cancel: &mut tokio::sync::watch::Receiver<bool>) {
    if *cancel.borrow() {
        return;
    }
    while cancel.changed().await.is_ok() {
        if *cancel.borrow() {
            return;
        }
    }
}

struct WsOutboundGuard<'a>(&'a StdMutex<Option<mpsc::UnboundedSender<Vec<u8>>>>);

impl Drop for WsOutboundGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *g = None;
    }
}

/// Reconnects forever with capped backoff until the returned receiver is dropped.
pub fn spawn(sess: Session, queue_state: Arc<StdMutex<WsQueueState>>) -> mpsc::Receiver<WsEvent> {
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let (tx, rx) = mpsc::channel(WS_EVENT_CHANNEL_CAPACITY);
    let config = WsConfig::from_env();
    tokio::spawn(async move {
        let _keep_cancel_alive = cancel_tx;
        run_reconnect_loop(sess, config, tx, queue_state, cancel_rx).await;
    });
    rx
}

/// Reconnects with capped backoff until `cancel` signals `true` or the receiver is dropped.
pub fn spawn_cancellable(
    sess: Session,
    queue_state: Arc<StdMutex<WsQueueState>>,
    cancel: tokio::sync::watch::Receiver<bool>,
) -> mpsc::Receiver<WsEvent> {
    let (tx, rx) = mpsc::channel(WS_EVENT_CHANNEL_CAPACITY);
    let config = WsConfig::from_env();
    tokio::spawn(async move {
        run_reconnect_loop(sess, config, tx, queue_state, cancel).await;
    });
    rx
}

async fn run_reconnect_loop(
    sess: Session,
    config: WsConfig,
    tx: mpsc::Sender<WsEvent>,
    queue_state: Arc<StdMutex<WsQueueState>>,
    mut cancel: tokio::sync::watch::Receiver<bool>,
) {
    let mut backoff = config.initial_backoff;
    let mut endpoint_idx = 0usize;
    loop {
        if *cancel.borrow() || tx.is_closed() {
            break;
        }
        let mut was_authed = false;
        match run_once(
            &sess,
            &config,
            &tx,
            endpoint_idx,
            &queue_state,
            &mut cancel,
            &mut was_authed,
        )
        .await
        {
            Ok(reason) => ws_trace!("closed: {reason}"),
            Err(e) => ws_trace!("error: {e:#}"),
        }
        if *cancel.borrow() || tx.is_closed() {
            break;
        }
        if was_authed {
            backoff = config.initial_backoff;
        }
        // `3002 NOT_FOUND_WORKER` means this shard does not host the session; rotate.
        endpoint_idx = endpoint_idx.wrapping_add(1);
        tokio::select! {
            _ = wait_ws_cancelled(&mut cancel) => break,
            _ = tokio::time::sleep(jittered_backoff(backoff, now_ms().wrapping_add(endpoint_idx as u64))) => {}
        }
        backoff = backoff.saturating_mul(2).min(config.max_backoff);
    }
}

async fn send_binary_bounded<S>(ws: &mut S, frame: Vec<u8>, timeout: Duration) -> Result<()>
where
    S: SinkExt<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    tokio::time::timeout(timeout, ws.send(Message::Binary(frame.into())))
        .await
        .map_err(|elapsed| anyhow!("ws send timed out: {elapsed}"))?
        .map_err(Into::into)
}

async fn dispatch_sends<S>(ws: &mut S, sends: Vec<WsSend>, send_timeout: Duration) -> Result<()>
where
    S: SinkExt<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    for send in sends {
        let res = send_binary_bounded(ws, send.frame, send_timeout).await;
        match res {
            Ok(()) => {
                if let Some(label) = send.trace_label {
                    ws_trace!("{label}");
                }
            }
            Err(err) if send.fatal_on_error => return Err(err),
            Err(err) => {
                ws_trace!("non-fatal ws send failed: {err:#}");
            }
        }
    }
    Ok(())
}

async fn dispatch_outcome<S>(
    ws: &mut S,
    tx: &mpsc::Sender<WsEvent>,
    outcome: WsFrameOutcome,
    send_timeout: Duration,
) -> Result<()>
where
    S: SinkExt<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    if outcome.emit_before_sends {
        if let Some(ev) = outcome.event {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "ws event receiver may have been dropped on shutdown"
            )]
            let _ = tx.send(ev).await;
        }
        dispatch_sends(ws, outcome.sends, send_timeout).await?;
    } else {
        dispatch_sends(ws, outcome.sends, send_timeout).await?;
        if let Some(ev) = outcome.event {
            #[allow(
                clippy::let_underscore_must_use,
                reason = "ws event receiver may have been dropped on shutdown"
            )]
            let _ = tx.send(ev).await;
        }
    }
    Ok(())
}

fn build_ws_request(
    url: &str,
    zpw_sek: Option<&str>,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
    let mut req = url.into_client_request()?;
    let h = req.headers_mut();
    if crate::endpoints::is_zalo_cookie_host(url) {
        if let Some(sek) = zpw_sek.filter(|s| !s.is_empty()) {
            h.insert(
                COOKIE,
                HeaderValue::from_str(&format!("zpw_sek={sek}; _zlang=vi"))?,
            );
            h.insert("zpw_sek", HeaderValue::from_str(sek)?);
        }
    }
    h.insert(
        ORIGIN,
        HeaderValue::from_static(crate::endpoints::CHAT_ORIGIN),
    );
    h.insert(USER_AGENT, HeaderValue::from_static(UA));
    Ok(req)
}

async fn run_once(
    sess: &Session,
    config: &WsConfig,
    tx: &mpsc::Sender<WsEvent>,
    endpoint_idx: usize,
    queue_state: &Arc<StdMutex<WsQueueState>>,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
    was_authed: &mut bool,
) -> Result<String> {
    let mut engine = WsProtocolEngine::new(config.clone());
    let url = engine.build_ws_url(
        &sess.domains.ws,
        &sess.common_params(),
        endpoint_idx,
        now_ms(),
    );
    ws_trace!("connect {}", redact_url(&url));

    let req = build_ws_request(&url, sess.zpw_sek.as_deref())?;

    let connect_res = tokio::select! {
        _ = wait_ws_cancelled(cancel) => return Ok("cancelled".into()),
        res = tokio::time::timeout(config.connect_timeout, connect_async(req)) => res,
    };
    let (mut ws, resp) = match connect_res {
        Err(_) => bail!("ws handshake timed out"),
        Ok(Ok(pair)) => pair,
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp))) => {
            bail!("ws handshake status {}", resp.status());
        }
        Ok(Err(e)) => return Err(e.into()),
    };
    ws_trace!("handshake {}", resp.status());

    let mut ping = tokio::time::interval(engine.config().ping_interval);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping.tick().await;
    let liveness_timeout = ws_liveness_timeout(config);
    let mut last_rx = tokio::time::Instant::now();

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    {
        let mut g = sess.ws_outbound.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(out_tx);
    }
    let _outbound_guard = WsOutboundGuard(&sess.ws_outbound);

    loop {
        tokio::select! {
            _ = wait_ws_cancelled(cancel) => {
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "best-effort bounded websocket close frame on cancellation"
                )]
                let _ = tokio::time::timeout(Duration::from_millis(250), ws.close(None)).await;
                return Ok("cancelled".into());
            }
            _ = ping.tick() => {
                if last_rx.elapsed() > liveness_timeout {
                    bail!(
                        "ws liveness timeout ({:.1}s without inbound frame)",
                        last_rx.elapsed().as_secs_f32()
                    );
                }
                if let Some(frame) = engine.on_ping_tick(now_ms()) {
                    send_binary_bounded(&mut ws, frame, config.send_timeout).await?;
                    ws_trace!("-> ping");
                }
            }
            Some(frame) = out_rx.recv() => {
                if let Some(frame) = engine.on_outbound_frame(frame) {
                    send_binary_bounded(&mut ws, frame, config.send_timeout).await?;
                    ws_trace!("-> outbound ws frame");
                }
            }
            incoming = ws.next() => {
                let Some(incoming) = incoming else {
                    return Ok("eof".into());
                };
                let incoming = incoming?;
                last_rx = tokio::time::Instant::now();
                let buf = match incoming {
                    Message::Binary(b) => b,
                    Message::Text(t) => {
                        ws_trace!("<- text {}", truncate(t.as_str(), 200));
                        continue;
                    }
                    Message::Ping(p) => {
                        tokio::time::timeout(config.send_timeout, ws.send(Message::Pong(p)))
                            .await
                            .map_err(|elapsed| anyhow!("ws pong timed out: {elapsed}"))??;
                        continue;
                    }
                    Message::Close(c) => return Ok(format!("close {c:?}")),
                    _ => continue,
                };

                let outcome = engine.on_binary_frame(&buf, queue_state.as_ref())?;
                if engine.is_authed() {
                    *was_authed = true;
                }
                dispatch_outcome(&mut ws, tx, outcome, config.send_timeout).await?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::sink;
    use serde_json::json;

    #[tokio::test]
    async fn dispatch_outcome_delivers_event_when_nonfatal_send_fails() {
        let mut failing_sink = Box::pin(sink::unfold((), |(), _msg: Message| async {
            Err::<(), tokio_tungstenite::tungstenite::Error>(
                tokio_tungstenite::tungstenite::Error::ConnectionClosed,
            )
        }));
        let (tx, mut rx) = mpsc::channel(8);
        let outcome = WsFrameOutcome {
            event: Some(WsEvent {
                cmd: 533,
                sub_cmd: 0,
                version: 1,
                payload: json!({ "ok": true }),
                ws_cursor_snapshot: None,
            }),
            emit_before_sends: false,
            sends: vec![WsSend {
                frame: vec![1, 2, 3, 4],
                fatal_on_error: false,
                trace_label: None,
            }],
        };

        dispatch_outcome(&mut failing_sink, &tx, outcome, Duration::from_secs(1))
            .await
            .expect("non-fatal send failure must not abort");
        let ev = rx.try_recv().expect("event must still be emitted");
        assert_eq!(ev.cmd, 533);
    }

    #[tokio::test]
    async fn dispatch_outcome_emits_authen_before_propagating_fatal_send_error() {
        let mut failing_sink = Box::pin(sink::unfold((), |(), _msg: Message| async {
            Err::<(), tokio_tungstenite::tungstenite::Error>(
                tokio_tungstenite::tungstenite::Error::ConnectionClosed,
            )
        }));
        let (tx, mut rx) = mpsc::channel(8);
        let outcome = WsFrameOutcome {
            event: Some(WsEvent {
                cmd: 1,
                sub_cmd: 1,
                version: 1,
                payload: json!({ "error_code": 0 }),
                ws_cursor_snapshot: None,
            }),
            emit_before_sends: true,
            sends: vec![WsSend {
                frame: vec![1, 2, 3, 4],
                fatal_on_error: true,
                trace_label: None,
            }],
        };

        let res = dispatch_outcome(&mut failing_sink, &tx, outcome, Duration::from_secs(1)).await;
        assert!(res.is_err());
        let ev = rx
            .try_recv()
            .expect("AUTHEN event must be emitted before fatal pull send");
        assert_eq!(ev.cmd, 1);
    }

    #[test]
    fn build_ws_request_gates_zpw_sek_to_zalo_hosts_inv2() {
        let zalo_req =
            build_ws_request("wss://ws1-msg.chat.zalo.me/?t=1", Some("sek-token")).unwrap();
        assert!(zalo_req.headers().contains_key(COOKIE));
        assert!(zalo_req.headers().contains_key("zpw_sek"));

        let other_req = build_ws_request("wss://example.test/?t=1", Some("sek-token")).unwrap();
        assert!(!other_req.headers().contains_key(COOKIE)); // (INV-2)
        assert!(!other_req.headers().contains_key("zpw_sek")); // (INV-2)
    }

    #[test]
    fn jittered_backoff_stays_within_plus_minus_25_percent() {
        let base = Duration::from_secs(4);
        for seed in 0..64 {
            let j = jittered_backoff(base, seed);
            assert!(j >= Duration::from_millis(3000), "too low: {j:?}");
            assert!(j <= Duration::from_millis(5000), "too high: {j:?}");
        }
    }

    #[test]
    fn ws_liveness_timeout_covers_two_pings_plus_send_timeout() {
        let cfg = WsConfig::default();
        assert_eq!(
            ws_liveness_timeout(&cfg),
            cfg.ping_interval * 2 + cfg.send_timeout
        );
    }
}
