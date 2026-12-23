//! forjar-arbiter: arbiter daemon engine. Holds the `board/feed-v1` types for the live board.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(not(target_arch = "wasm32"))]
pub mod arbiter;
#[cfg(not(target_arch = "wasm32"))]
pub mod assets;
#[cfg(not(target_arch = "wasm32"))]
pub mod conn;
pub mod feed;
#[cfg(not(target_arch = "wasm32"))]
pub mod github;
pub mod serve;
#[cfg(not(target_arch = "wasm32"))]
pub mod server;
