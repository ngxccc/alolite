use tracing_subscriber::layer::SubscriberExt;

/// Initializes the global Tracy `tracing` subscriber once.
/// Calling this multiple times is a safe no-op.
pub(crate) fn init() {
    // Ignore `SetGlobalDefaultError`: `init()` is intentionally idempotent if a subscriber is already installed.
    let _ = tracing::subscriber::set_global_default(
        tracing_subscriber::registry().with(tracing_tracy::TracyLayer::default()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_is_idempotent_and_does_not_panic() {
        init();
        init();
    }
}
