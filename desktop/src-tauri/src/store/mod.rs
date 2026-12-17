//! Persistent state in the app data folder: settings, queue, trusted hosts, sites and their secrets.

pub mod archive;
pub mod certificates;
pub mod json_file;
pub mod known_hosts;
pub mod queue;
pub mod secrets;
pub mod settings;
pub mod sites;
pub mod tls_hosts;
