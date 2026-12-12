use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

/// Error returned when an HTTP(S) URL is invalid or points to a non-public host/IP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockedUrlError;

impl fmt::Display for BlockedUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("URL is invalid or points to a non-public address")
    }
}

impl std::error::Error for BlockedUrlError {}

#[derive(Debug, Default)]
pub struct PublicDnsResolver;

impl reqwest::dns::Resolve for PublicDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let resolved = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|err| -> Box<dyn std::error::Error + Send + Sync> { Box::new(err) })?;
            let addrs: Vec<std::net::SocketAddr> = resolved.collect();
            if addrs.is_empty() || addrs.iter().any(|addr| is_non_public_ip(addr.ip())) {
                let err: Box<dyn std::error::Error + Send + Sync> = Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "blocked connection to non-public IP address",
                ));
                return Err(err);
            }
            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

pub fn build_ssrf_safe_client(
    timeout: Option<Duration>,
    max_redirects: usize,
) -> Result<reqwest::Client, reqwest::Error> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            return attempt.stop();
        }
        if validate_public_http_url(attempt.url().as_str()).is_err() {
            return attempt.error("blocked redirect target");
        }
        attempt.follow()
    });
    let mut builder = reqwest::Client::builder()
        .cookie_store(false)
        .dns_resolver(Arc::new(PublicDnsResolver))
        .redirect(policy)
        .connect_timeout(Duration::from_secs(10));
    if let Some(t) = timeout {
        builder = builder.timeout(t);
    }
    builder.build()
}

pub fn validate_public_http_url(raw_url: &str) -> Result<(), BlockedUrlError> {
    let parsed = reqwest::Url::parse(raw_url).map_err(|_err| BlockedUrlError)?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(BlockedUrlError);
    }
    let Some(host) = parsed.host_str() else {
        return Err(BlockedUrlError);
    };
    let lower_host = host.to_ascii_lowercase();
    let trimmed_host = lower_host.trim_end_matches('.');
    if trimmed_host == "localhost" || trimmed_host.ends_with(".localhost") {
        return Err(BlockedUrlError);
    }
    let stripped = trimmed_host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = stripped.parse::<IpAddr>() {
        if is_non_public_ip(ip) {
            return Err(BlockedUrlError);
        }
    }
    Ok(())
}

pub fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_non_public_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}
