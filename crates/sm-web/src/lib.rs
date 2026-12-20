//! Embedded Axum HTTP server, API routes, SSR Web UI with Markdown editor, and optional `/mcp`.

pub mod router;
pub mod views;

pub use router::{AppState, build_router};
