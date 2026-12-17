//! Clients and servers that talk to Roblox and to local scripts.

pub mod auth;
pub mod batch;
pub mod cookie_rotation;
pub mod endpoints;
pub mod fastflag_allowlist;
// Trava dos hosts que o app pode contatar (só em teste).
#[cfg(test)]
mod host_allowlist;
pub mod http_client;
pub mod net_diag;
pub mod roblox;
pub mod roblox_status;
#[cfg(feature = "webserver")]
pub mod secret;
pub mod secure_dns;
#[cfg(feature = "webserver")]
pub mod server;
