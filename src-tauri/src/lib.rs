//! Agent Surface: живые интерактивные окна, которыми агенты управляют по MCP.

pub mod app;
pub mod cli;
pub mod json;
pub mod mcp;
pub mod server;
pub mod spec;
pub mod store;
pub mod windows;

pub const NAME: &str = "agent-surface";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_PORT: u16 = 4390;
