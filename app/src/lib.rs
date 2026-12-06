//! opensay-app —— 练习状态的 Actor 与 UI 无关的用例编排层。
//!
//! 模型调用属于长 IO，在 `service` 里于 Actor 之外完成后再投递，
//! 因此不会占用状态的串行通道（见 `actor.rs` 顶部说明）。

pub mod actor;
pub mod bootstrap;
pub mod service;

pub use actor::{CoachActor, CoachCommand, CoachHandle, CurrentContext, PersistMeta, Reply};
pub use bootstrap::App;
pub use service::{CoachService, StreamEvent};
