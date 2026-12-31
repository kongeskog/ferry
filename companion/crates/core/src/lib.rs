//! Ferry's engine: feeds, downloads, tools and device transfer. No GUI code.

pub mod convert;
pub mod device;
pub mod download;
pub mod engine;
pub mod feeds;
pub mod http;
pub mod media;
pub mod model;
pub mod naming;
pub mod navidrome;
pub mod paths;
pub mod playlist;
pub mod proc;
pub mod resolve;
pub mod search;
pub mod spotify;
pub mod store;
pub mod tags;
pub mod tools;
pub mod ytdlp;

pub use engine::Engine;
pub use model::*;
pub use paths::Paths;
pub use search::{HitKind, SearchHit};
