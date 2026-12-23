//! The live board's page: rows from a `board/feed-v1` document, drawn on a canvas.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(target_arch = "wasm32")]
pub mod browser;
pub mod live;
pub mod model;
pub mod page;
