//! Wires the Cursor-facing API routes.

pub mod bidi;
mod handlers;
pub mod proxy;
mod run_inference;
pub mod run_sse;

pub use handlers::router;
pub use run_inference::RunInferenceSessions;
