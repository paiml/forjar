//! Local runtime for FJ-SERVERLESS-001 (section 5).
//!
//! W16 ships the in-memory queue core only: a pure state machine where every
//! command takes `now` in milliseconds, so the caller owns the clock and no
//! test ever sleeps. The network front (W17) and the JSONL journal (W17) are
//! not here.

pub mod queue;

pub use queue::{
    DeadLetter, Delivery, LocalQueue, MessageId, QueueConfig, QueueError, ReceiptHandle,
};
