//! Mediarr server. The binary in `main.rs` wires these parts together.

pub mod accounts;
pub mod admin;
pub mod auto;
pub mod blocklist;
pub mod bootstrap;
pub mod config;
pub mod dbcheck;
pub mod downloads;
pub mod healthcheck;
pub mod hosts;
pub mod http;
pub mod library;
pub mod modules;
pub mod outbound;
pub mod prowlarr;
pub mod qbittorrent;
mod release_name;
mod secretfile;
pub mod server;
pub mod settings;
pub mod signin;
pub mod storage;
pub mod tmdb;
pub mod torrent;
pub mod torznab;
mod write_timeout;
