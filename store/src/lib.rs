//! opensay-store —— 持久化适配器。
//!
//! 目前只提供 SQLite 实现；端口定义在 `opensay_core::session::SessionRepo`。

pub mod sqlite;

pub use sqlite::SqliteRepo;
