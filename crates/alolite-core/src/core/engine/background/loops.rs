use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use super::super::lifecycle::wait_cancelled;
use super::super::CoreEngine;
use alolite_protocol::session::Session;
use alolite_services::updater::fetch_github_latest_release;

#[derive(Default)]
struct WsSupervisorState {
    rx: Option<tokio::sync::mpsc::Receiver<alolite_protocol::socket::WsEvent>>,
    cancel_tx: Option<tokio::sync::watch::Sender<bool>>,
    sek: String,
    epoch: u64,
    gen: u64,
    session: Option<Session>,
}

impl WsSupervisorState {
    fn cancel(&mut self) {
        if let Some(c) = self.cancel_tx.take() {
            let _ = c.send_replace(true);
        }
        self.rx = None;
        self.sek.clear();
        self.session = None;
        self.epoch = 0;
    }
}

impl CoreEngine {
    pub fn start_background_loops(self: &Arc<Self>, api_port: Option<u16>) {
        if self.lifecycle.is_shutdown() {
            return;
        }
        if self
            .background_loops_started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        self.spawn_startup_bootstrap_loop();
        self.spawn_poll_loop();
        self.spawn_local_http_server_loop(api_port);
        self.spawn_ws_supervisor_loop();
        if !self.sink.is_headless() {
            self.spawn_auto_update_loop();
        }
    }

    fn spawn_startup_bootstrap_loop(self: &Arc<Self>) {
        let engine = Arc::clone(self);
        let mut root_rx = self.lifecycle.root_rx();
        self.lifecycle.spawn_background(async move {
            tokio::select! {
                _ = wait_cancelled(&mut root_rx) => return,
                _ = engine.load_startup_session() => {}
            }
            let has_credentials = engine.lock_session().has_live_credentials();
            if !has_credentials || *root_rx.borrow() {
                return;
            }
            let mut backoff_secs = 2u64;
            loop {
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => return,
                    _ = engine.refresh_threads(false) => {}
                }
                if engine.is_session_verified() || *root_rx.borrow() {
                    break;
                }
                let should_retry = {
                    let s = engine.lock_session();
                    s.has_live_credentials() && !s.is_expired_marked()
                };
                if !should_retry {
                    return;
                }
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => return,
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                }
                backoff_secs = (backoff_secs.saturating_mul(2)).min(10);
            }
            tokio::select! {
                _ = wait_cancelled(&mut root_rx) => return,
                _ = engine.fetch_and_apply_server_info_unlocked() => {}
            }
            if !engine.sink.is_headless() {
                let (s, uin, epoch) = engine.session_rpc_context();
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => {}
                    _ = engine.prefetch_stickers_for_session(&s, &uin, epoch) => {}
                }
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => {}
                    _ = engine.sync_conversation_labels_for_session(&s, &uin, epoch) => {}
                }
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => {}
                    _ = engine.sync_quick_messages_for_session(&s, &uin, epoch) => {}
                }
            }
        });
    }

    fn spawn_poll_loop(self: &Arc<Self>) {
        let engine = Arc::clone(self);
        let mut root_rx = self.lifecycle.root_rx();
        self.lifecycle.spawn_background(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(1200));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => break,
                    _ = tick.tick() => {
                        tokio::select! {
                            _ = wait_cancelled(&mut root_rx) => break,
                            _ = engine.poll_once() => {}
                        }
                    }
                }
            }
        });
    }

    fn spawn_local_http_server_loop(self: &Arc<Self>, api_port: Option<u16>) {
        let Some(port) = api_port.filter(|&p| p > 0) else {
            return;
        };
        if let Some(starter) = self.local_http_server.clone() {
            let engine = Arc::clone(self);
            let mut root_rx = self.lifecycle.root_rx();
            self.lifecycle.spawn_background(async move {
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => {}
                    _ = async move {
                        engine.load_startup_session().await;
                        if let Err(err) = starter(engine, port).await {
                            alolite_common::logger::log_error(
                                "mcp",
                                &format!("run_local_http_server: {err}"),
                            );
                        }
                    } => {}
                }
            });
        } else {
            alolite_common::logger::log_tag(
                "mcp",
                alolite_common::logger::LogLevel::Warn,
                &format!(
                    "api_port={port} requested without a registered local_http_server starter; skipping local HTTP server"
                ),
            );
        }
    }

    fn ws_reconnect_check(
        &self,
        ws: &WsSupervisorState,
    ) -> (bool, bool, u64, Option<(String, String, Session)>) {
        // The socket authenticates with the same cookie, so it must not be opened
        // before the server accepted the credentials; a restored-but-dead
        // `zpw_sek` otherwise produces a rejected handshake on every reconnect.
        if !self.is_session_verified() {
            return (false, false, 0, None);
        }
        let cur_epoch = self.store.current_epoch();
        let cur_ws_gen = self.ws_reconnect_gen.load(Ordering::Acquire);
        let s = self.lock_session();
        if !s.has_live_credentials() {
            return (false, false, cur_epoch, None);
        }
        let sek_ref = s.zpw_sek.as_deref().unwrap_or_default();
        let need = !sek_ref.is_empty()
            && (ws.rx.is_none()
                || ws.sek != sek_ref
                || ws.epoch != cur_epoch
                || ws.gen != cur_ws_gen);
        let snap = need.then(|| {
            let uin = s.login.as_ref().map(|l| l.uin.clone()).unwrap_or_default();
            (sek_ref.to_string(), uin, s.clone())
        });
        (true, need, cur_epoch, snap)
    }

    fn spawn_ws_supervisor_loop(self: &Arc<Self>) {
        let engine = Arc::clone(self);
        let mut root_rx = self.lifecycle.root_rx();
        let mut account_rx = self.lifecycle.account_rx();
        self.lifecycle.spawn_background(async move {
            let mut ws = WsSupervisorState::default();
            loop {
                if *root_rx.borrow() {
                    ws.cancel();
                    break;
                }
                if *account_rx.borrow() {
                    ws.cancel();
                    account_rx = engine.lifecycle.account_rx();
                }
                let (has_creds, needs_reconnect, cur_epoch, reconnect_snap) =
                    engine.ws_reconnect_check(&ws);
                if !has_creds {
                    ws.cancel();
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => break,
                        _ = wait_cancelled(&mut account_rx) => {
                            account_rx = engine.lifecycle.account_rx();
                        }
                        _ = tokio::time::sleep(Duration::from_secs(3)) => {}
                    }
                    continue;
                }
                if needs_reconnect {
                    if let Some((cur_sek, uin, s_snap)) = reconnect_snap {
                        if engine.store.matches_account_epoch(&uin, cur_epoch) {
                            ws.cancel();
                            ws.sek = cur_sek;
                            ws.epoch = cur_epoch;
                            ws.gen = engine.ws_reconnect_gen.load(Ordering::Acquire);
                            ws.session = Some(s_snap.clone());
                            let initial_ws = engine.store.load_ws_queue_state_for(&uin).await;
                            let ws_state = Arc::new(std::sync::Mutex::new(initial_ws));
                            let (conn_tx, conn_rx) = tokio::sync::watch::channel(false);
                            ws.cancel_tx = Some(conn_tx);
                            engine.outbox_dirty.store(true, Ordering::Release);
                            ws.rx = Some(alolite_protocol::socket::spawn_cancellable(
                                s_snap, ws_state, conn_rx,
                            ));
                        } else {
                            ws.cancel();
                        }
                    }
                }
                if let Some(rx) = ws.rx.as_mut() {
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => {
                            ws.cancel();
                            break;
                        }
                        _ = wait_cancelled(&mut account_rx) => {
                            ws.cancel();
                            account_rx = engine.lifecycle.account_rx();
                        }
                        recv = tokio::time::timeout(Duration::from_millis(1500), rx.recv()) => {
                            match recv {
                                Ok(Some(ev)) => {
                                    if engine.store.current_epoch() != ws.epoch {
                                        ws.cancel();
                                        continue;
                                    }
                                    if let Some(ref ws_sess) = ws.session {
                                        engine
                                            .handle_ws_event_at_epoch(ws_sess, ws.epoch, ev)
                                            .await;
                                    }
                                }
                                Ok(None) => {
                                    ws.cancel();
                                    tokio::select! {
                                        _ = wait_cancelled(&mut root_rx) => break,
                                        _ = wait_cancelled(&mut account_rx) => {
                                            account_rx = engine.lifecycle.account_rx();
                                        }
                                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                                    }
                                }
                                Err(_) => {}
                            }
                        }
                    }
                } else {
                    tokio::select! {
                        _ = wait_cancelled(&mut root_rx) => break,
                        _ = wait_cancelled(&mut account_rx) => {
                            account_rx = engine.lifecycle.account_rx();
                        }
                        _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    }
                }
            }
        });
    }

    fn spawn_auto_update_loop(self: &Arc<Self>) {
        let engine = Arc::clone(self);
        let mut root_rx = self.lifecycle.root_rx();
        self.lifecycle.spawn_background(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(30 * 60));
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = wait_cancelled(&mut root_rx) => break,
                    _ = ticker.tick() => {
                        if !engine.settings().auto_check_updates {
                            continue;
                        }
                        let res = tokio::select! {
                            _ = wait_cancelled(&mut root_rx) => break,
                            r = fetch_github_latest_release() => r,
                        };
                        engine.handle_update_check_result(res, true).await;
                    }
                }
            }
        });
    }
}
