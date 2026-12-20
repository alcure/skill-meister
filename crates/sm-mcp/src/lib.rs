//! Opt-in lean MCP JSON-RPC 2.0 server (8 tools) and format-preserving harness installer.

pub mod install;
pub mod server;

pub use install::install_mcp_config;
pub use server::{McpServer, tool_definitions};
