use tracing_subscriber::layer::SubscriberExt;

/// Initializes the global Tracy `tracing` subscriber once.
/// Calling this multiple times is a safe no-op.
pub(crate) fn init() {
    let _ = tracing::subscriber::set_global_default(
        tracing_subscriber::registry().with(tracing_tracy::TracyLayer::default()),
    );
}

/// Opens a named Tracy span for measuring a hot-path block.
#[allow(dead_code, reason = "helper used by future call/UI instrumentation")]
pub(crate) fn enter_span(name: &'static str) -> tracing::span::EnteredSpan {
    tracing::info_span!("alolite", zone = name).entered()
}

/// Emits a lightweight Tracy message event.
#[allow(dead_code, reason = "helper used by future call/UI instrumentation")]
pub(crate) fn mark_event(name: &'static str) {
    tracing::info!(event = name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_is_idempotent_and_does_not_panic() {
        init();
        init();
    }

    #[test]
    fn span_and_event_helpers_do_not_panic() {
        init();
        let _span = enter_span("test_zone");
        mark_event("test_event");
    }
}
