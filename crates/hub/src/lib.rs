//! Núcleo del Streamer Hub en Rust: servidor local de overlays, bus de eventos y plataformas.

pub mod backup;
pub mod bus;
pub mod canvas;
pub mod casino;
pub mod chaos;
pub mod chat_look;
pub mod clip_audio;
pub mod clip_auto;
#[cfg(test)]
mod clip_bench;
pub mod clip_blocks;
pub mod clip_captions;
pub mod clip_censor;
pub mod clip_edit;
pub mod clip_file;
pub mod clip_learn;
pub mod clip_long;
pub mod clip_player;
pub mod clip_sounds;
pub mod clip_story;
pub mod clip_subs;
pub mod clip_talk;
pub mod clip_timeline;
pub mod clip_track;
pub mod clip_vod;
pub mod clip_web;
pub mod clip_ytdlp;
pub mod clip_sources;
pub mod ffmpeg;
pub mod clipper;
pub mod commands;
pub mod community;
pub mod deck;
pub mod config;
pub mod emotes;
pub mod events;
pub mod aichar;
pub mod aichar_llm;
pub mod alerts;
pub mod alert_sources;
pub mod chat_mood;
pub mod chat_style;
pub mod kick_account;
pub mod mic;
pub mod update;
pub mod whisper;
mod words;
pub mod kick;
pub mod kick_events;
pub mod overlay_theme;
pub mod origin;
pub mod secret;
pub mod server;
pub mod hotkeys;
pub mod kickplays;
pub mod nowplaying;
pub mod obs;
pub mod points;
pub mod app_log;
pub mod store;
pub mod subathon;
pub mod sync;
pub mod summary;
pub mod videoshare;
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
pub mod youtube_upload;

pub use bus::Bus;
pub use config::Config;
pub use events::{ChatMessage, HubEvent, Platform, PlatformStatus};

/// El navegador con el que se presentan los pedidos a TikTok, YouTube y otras páginas: se actualiza acá.
pub(crate) const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
