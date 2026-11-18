//! Núcleo del Streamer Hub en Rust: servidor local de overlays, bus de eventos y plataformas.

pub mod backup;
pub mod bus;
pub mod config;
pub mod events;
pub mod alerts;
pub mod kick;
pub mod kick_events;
pub mod origin;
pub mod server;
pub mod store;
pub mod tiktok;
pub mod tiktok_proto;
pub mod tts;
#[cfg(windows)]
pub mod tts_external;
#[cfg(windows)]
pub mod tts_piper;
#[cfg(windows)]
pub mod tts_sapi;
#[cfg(windows)]
pub mod tts_service;
pub mod twitch;
pub mod youtube;

pub use bus::Bus;
pub use config::Config;
pub use events::{ChatMessage, HubEvent, Platform, PlatformStatus};
