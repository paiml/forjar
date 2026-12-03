//! Local runtime for FJ-SERVERLESS-001 (section 5).
//!
//! W16a ships the in-memory queue core: a pure state machine where every
//! command takes `now` in milliseconds, so the caller owns the clock and no
//! test sleeps. Dead-lettering, redrive (W16b), the network front and the
//! JSONL journal (W17) are not here.

pub mod queue;

pub use queue::{Delivery, LocalQueue, MessageId, QueueConfig, QueueError, ReceiptHandle};
