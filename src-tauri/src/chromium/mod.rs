//! Bundled Chromium: download, launch, DevTools client and the browser commands.

mod cdp;
pub(crate) mod commands;
pub(crate) mod diagnose;
mod download;
mod manager;
pub(crate) mod page_load;

pub use manager::ChromiumManager;
