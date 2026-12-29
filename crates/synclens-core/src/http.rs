//! The HTTP client that health checks, the updater and the API share.

use std::sync::Arc;
use std::time::Duration;

use ureq::Agent;
use ureq::config::ConfigBuilder;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::typestate::AgentScope;

/// Trusts the system's certificates and returns error statuses as responses.
fn config() -> ConfigBuilder<AgentScope> {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .build();
    Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        // Never reuse a connection: one opened while DNS pointed elsewhere
        // (before a VPN came up, say) would be probed forever.
        .max_idle_connections(0)
        .tls_config(tls)
}

/// A client whose requests take at most `timeout` in all.
pub fn agent(timeout: Duration) -> Agent {
    config().timeout_global(Some(timeout)).build().new_agent()
}

/// A client that waits `timeout` for a reply to start, but longer for a large
/// one to arrive.
pub fn patient_agent(timeout: Duration) -> Agent {
    config()
        .timeout_connect(Some(timeout))
        .timeout_recv_response(Some(timeout))
        .timeout_recv_body(Some(Duration::from_secs(300)))
        .build()
        .new_agent()
}
