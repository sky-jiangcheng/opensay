//! opensay-eval —— 金标集回归工具。
//!
//! 脱离 UI 运行：对金标集重复打分，输出均值、标准差与判定一致性，
//! 用来回答「模型改版 / Prompt 改动后，打分是否还稳」。

pub mod dataset;
pub mod report;
pub mod runner;
pub mod scorer;

pub use dataset::{GoldCase, GoldSet};
pub use report::{to_markdown, CaseSummary, EvalReport};
pub use runner::{run, EvalOptions};
pub use scorer::{FixtureScorer, ModelScorer, Scorer, StubScorer};
