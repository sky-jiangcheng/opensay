//! 练习状态机：把「提交 → 打分 → 修改 → 达标 → AI 回复」固化成可测的显式状态。
//!
//! ```text
//!            SubmitAnswer                ApplyScore(pass)
//!   Idle ─────────────────▶ AwaitingScore ─────────────────▶ TurnComplete
//!    ▲                          │                                 │
//!    │                          │ ApplyScore(fail)                │ NextTurn
//!    │                          ▼                                 │
//!    │                    NeedsCorrection ──────SubmitAnswer──────┘
//!    │                          │
//!    └──────── Reset ───────────┘
//! ```
//!
//! 超过 `max_attempts` 后，即使仍未达标也会放行到 `TurnComplete`，
//! 避免用户被卡死——这是「最佳努力放行」而非「通过」。

use crate::config::Thresholds;
use crate::scoring::{ScoreReport, Verdict};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeState {
    /// 无进行中的一轮练习。
    Idle,
    /// 已提交回答，等待打分结果。
    AwaitingScore,
    /// 未达标，等待用户修改后重发。
    NeedsCorrection,
    /// 本轮完成，AI 可以回复。
    TurnComplete,
}

impl PracticeState {
    pub fn as_str(self) -> &'static str {
        match self {
            PracticeState::Idle => "idle",
            PracticeState::AwaitingScore => "awaiting_score",
            PracticeState::NeedsCorrection => "needs_correction",
            PracticeState::TurnComplete => "turn_complete",
        }
    }

    /// 从落库的字符串恢复。
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "idle" => Some(PracticeState::Idle),
            "awaiting_score" => Some(PracticeState::AwaitingScore),
            "needs_correction" => Some(PracticeState::NeedsCorrection),
            "turn_complete" => Some(PracticeState::TurnComplete),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PracticeAction {
    SubmitAnswer,
    ApplyScore,
    NextTurn,
    Reset,
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("非法状态转移：当前 {from:?} 不接受动作 {action:?}")]
    InvalidTransition {
        from: PracticeState,
        action: PracticeAction,
    },
}

/// 一次状态转移的记录，用于 UI 动画与调试回放。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Transition {
    pub seq: u64,
    pub from: PracticeState,
    pub action: PracticeAction,
    pub to: PracticeState,
    /// 当前一轮内已提交次数。
    pub attempts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    pub note: String,
}

/// 状态机快照，可直接序列化给前端。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineSnapshot {
    pub state: PracticeState,
    /// 当前轮次，从 1 开始。由 Actor 结合持久化轮次注入。
    pub round: u32,
    /// 当前轮实际要回答的问题；首轮为话题，后续轮为老师的追问。
    #[serde(default)]
    pub prompt: String,
    pub attempts: u32,
    pub max_attempts: u32,
    pub attempts_remaining: u32,
    pub last_report: Option<ScoreReport>,
    pub history: Vec<Transition>,
}

/// 一次打分之后应进入的状态。
///
/// 这是「达标线 + 最大次数」规则的**唯一权威实现**：Actor 回放历史、
/// CLI / TUI / 前端展示「未达标放行」都必须调用它，避免各处各写一份公式
/// （历史回放曾只看 verdict，把「次数用尽强制放行」的轮次错放成「需修改」）。
pub fn state_after_score(
    verdict: Verdict,
    attempts: u32,
    thresholds: &Thresholds,
) -> PracticeState {
    if verdict.is_pass() || attempts >= thresholds.max_attempts {
        PracticeState::TurnComplete
    } else {
        PracticeState::NeedsCorrection
    }
}

/// 是否属于「次数用尽后的最佳努力放行」：未达标，但轮次已结束。
///
/// 与 `state_after_score` 同源：先看判定是否通过，再看次数是否用尽。
pub fn is_released(verdict: Verdict, attempts: u32, thresholds: &Thresholds) -> bool {
    !verdict.is_pass() && attempts >= thresholds.max_attempts
}

pub struct PracticeMachine {
    state: PracticeState,
    thresholds: Thresholds,
    /// 当前一轮内已提交次数（首次提交即 1）。
    attempts: u32,
    last_report: Option<ScoreReport>,
    history: Vec<Transition>,
    seq: u64,
    /// 最近一次 `apply_score` 之前的 `last_report`，用于落库失败时回滚。
    prev_last_report: Option<Option<ScoreReport>>,
}

impl PracticeMachine {
    pub fn new(thresholds: Thresholds) -> Self {
        PracticeMachine {
            state: PracticeState::Idle,
            thresholds,
            attempts: 0,
            last_report: None,
            history: Vec::new(),
            seq: 0,
            prev_last_report: None,
        }
    }

    /// 从持久化状态恢复。用于应用重启后继续未完成的一轮练习。
    ///
    /// `history` 不恢复——转移记录属于回放数据，由仓储层按需查询，
    /// 不参与状态判断，避免把展示数据混进领域状态。
    pub fn restore(
        thresholds: Thresholds,
        state: PracticeState,
        attempts: u32,
        last_report: Option<ScoreReport>,
    ) -> Self {
        PracticeMachine {
            state,
            thresholds,
            attempts,
            last_report,
            history: Vec::new(),
            seq: 0,
            prev_last_report: None,
        }
    }

    pub fn state(&self) -> PracticeState {
        self.state
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn attempts_remaining(&self) -> u32 {
        self.thresholds.max_attempts.saturating_sub(self.attempts)
    }

    pub fn last_report(&self) -> Option<&ScoreReport> {
        self.last_report.as_ref()
    }

    pub fn history(&self) -> &[Transition] {
        &self.history
    }

    pub fn snapshot(&self) -> MachineSnapshot {
        MachineSnapshot {
            state: self.state,
            round: 1,
            prompt: String::new(),
            attempts: self.attempts,
            max_attempts: self.thresholds.max_attempts,
            attempts_remaining: self.attempts_remaining(),
            last_report: self.last_report.clone(),
            history: self.history.clone(),
        }
    }

    /// 更新阈值（配置变更后生效）。只影响之后的判定，不追溯历史记录。
    pub fn set_thresholds(&mut self, thresholds: Thresholds) {
        self.thresholds = thresholds;
    }

    /// 用户提交（或修改后重发）。允许从 Idle / NeedsCorrection 进入。
    pub fn submit_answer(&mut self) -> Result<&Transition, StateError> {
        match self.state {
            PracticeState::Idle => {
                self.attempts = 1;
                self.last_report = None;
                self.transition(
                    PracticeAction::SubmitAnswer,
                    PracticeState::AwaitingScore,
                    None,
                    None,
                    "首次提交，等待打分".to_string(),
                )
            }
            PracticeState::NeedsCorrection => {
                self.attempts += 1;
                self.transition(
                    PracticeAction::SubmitAnswer,
                    PracticeState::AwaitingScore,
                    None,
                    None,
                    format!("第 {} 次提交，等待重新打分", self.attempts),
                )
            }
            from => Err(StateError::InvalidTransition {
                from,
                action: PracticeAction::SubmitAnswer,
            }),
        }
    }

    /// 撤销一次尚未打分的提交。
    ///
    /// 模型链路失败时使用：把状态机退回提交前的状态，用户无需新建会话即可重试。
    pub fn cancel_submit(&mut self) -> Result<(), StateError> {
        if self.state != PracticeState::AwaitingScore {
            return Err(StateError::InvalidTransition {
                from: self.state,
                action: PracticeAction::SubmitAnswer,
            });
        }
        match self.history.pop() {
            Some(t) => {
                self.state = t.from;
                self.attempts = self.attempts.saturating_sub(1);
                self.seq = self.seq.saturating_sub(1);
            }
            None => {
                // 恢复出来的状态机没有转移记录，直接回到可作答状态。
                self.state = PracticeState::Idle;
                self.attempts = 0;
            }
        }
        Ok(())
    }

    /// 打分结果回来。允许从 AwaitingScore 进入。
    ///
    /// - 达标：进入 `TurnComplete`。
    /// - 未达标但还有次数：进入 `NeedsCorrection`。
    /// - 未达标且次数用尽：放行到 `TurnComplete` 并标注 `released`。
    pub fn apply_score(&mut self, report: ScoreReport) -> Result<&Transition, StateError> {
        if self.state != PracticeState::AwaitingScore {
            return Err(StateError::InvalidTransition {
                from: self.state,
                action: PracticeAction::ApplyScore,
            });
        }

        let verdict = report.verdict(&self.thresholds);
        let total = report.total;
        self.prev_last_report = Some(self.last_report.clone());
        self.last_report = Some(report);

        // 状态判定交给权威函数；这里只负责挑选对应的提示文案。
        let to = state_after_score(verdict, self.attempts, &self.thresholds);
        let note = if verdict.is_pass() {
            match verdict {
                Verdict::AutoPassed => "达到自动放行线，直接完成".to_string(),
                _ => "达到确认线，本轮完成".to_string(),
            }
        } else if is_released(verdict, self.attempts, &self.thresholds) {
            "达到最大修改次数，按最佳努力放行".to_string()
        } else {
            format!(
                "未达标，剩余 {} 次修改机会",
                self.thresholds.max_attempts - self.attempts
            )
        };

        self.transition(
            PracticeAction::ApplyScore,
            to,
            Some(total),
            Some(verdict),
            note,
        )
    }

    /// 撤销最近一次 `apply_score`：把状态、`last_report`、历史与序号恢复到打分前。
    ///
    /// 调用方（如 Actor）在状态机已推进但落库失败时使用，保证「状态机与数据库
    /// 一致」——失败的这次打分对调用方而言等于没有发生过。
    /// 若最近一次转移不是 `apply_score`，则不做任何事。
    pub fn undo_last_apply_score(&mut self) {
        let Some(t) = self.history.last().cloned() else {
            return;
        };
        if t.action != PracticeAction::ApplyScore {
            return;
        }
        self.history.pop();
        self.seq = t.seq.saturating_sub(1);
        self.state = t.from;
        self.last_report = self.prev_last_report.take().flatten();
    }

    /// 进入下一轮。只允许从 `TurnComplete` 出发。
    pub fn next_turn(&mut self) -> Result<&Transition, StateError> {
        if self.state != PracticeState::TurnComplete {
            return Err(StateError::InvalidTransition {
                from: self.state,
                action: PracticeAction::NextTurn,
            });
        }
        self.attempts = 0;
        self.last_report = None;
        self.transition(
            PracticeAction::NextTurn,
            PracticeState::Idle,
            None,
            None,
            "进入下一轮".to_string(),
        )
    }

    /// 任意状态回到初始。用于「重新开始」或异常恢复。
    pub fn reset(&mut self) -> &Transition {
        let from = self.state;
        self.state = PracticeState::Idle;
        self.attempts = 0;
        self.last_report = None;
        let seq = self.next_seq();
        let rec = Transition {
            seq,
            from,
            action: PracticeAction::Reset,
            to: PracticeState::Idle,
            attempts: 0,
            total: None,
            verdict: None,
            note: "重置".to_string(),
        };
        self.history.push(rec);
        self.history.last().expect("just pushed")
    }

    fn transition(
        &mut self,
        action: PracticeAction,
        to: PracticeState,
        total: Option<u8>,
        verdict: Option<Verdict>,
        note: String,
    ) -> Result<&Transition, StateError> {
        let from = self.state;
        self.state = to;
        let seq = self.next_seq();
        self.history.push(Transition {
            seq,
            from,
            action,
            to,
            attempts: self.attempts,
            total,
            verdict,
            note,
        });
        Ok(self.history.last().expect("just pushed"))
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::DimensionScore;

    fn report(total: u8) -> ScoreReport {
        ScoreReport {
            dimensions: vec![DimensionScore {
                name: "语法".to_string(),
                score: total,
                weight: 1.0,
                comment: None,
            }],
            total,
            comments: vec![],
            ..Default::default()
        }
    }

    fn machine() -> PracticeMachine {
        // 显式给 3 次：状态机的多轮修改路径仍要被覆盖。
        // 产品默认值已改为单次提交（见 `default_is_single_attempt`）。
        PracticeMachine::new(Thresholds {
            confirm_score: 85,
            auto_pass_score: 90,
            max_attempts: 3,
        })
    }

    /// 产品默认阈值：陪练单次提交即放行，不再要求改到达标。
    #[test]
    fn default_is_single_attempt() {
        let thresholds = Thresholds::default();
        assert_eq!(thresholds.max_attempts, 1);

        let mut m = PracticeMachine::new(thresholds);
        m.submit_answer().unwrap();
        let t = m.apply_score(report(40)).unwrap().clone();
        assert_eq!(t.to, PracticeState::TurnComplete, "未达标也要直接放行");
        assert!(is_released(Verdict::NeedsCorrection, 1, &thresholds));
    }

    #[test]
    fn happy_path_auto_pass() {
        let mut m = machine();
        assert_eq!(m.state(), PracticeState::Idle);

        m.submit_answer().unwrap();
        assert_eq!(m.state(), PracticeState::AwaitingScore);
        assert_eq!(m.attempts(), 1);

        let t = m.apply_score(report(95)).unwrap().clone();
        assert_eq!(t.to, PracticeState::TurnComplete);
        assert_eq!(t.verdict, Some(Verdict::AutoPassed));
        assert_eq!(m.state(), PracticeState::TurnComplete);

        m.next_turn().unwrap();
        assert_eq!(m.state(), PracticeState::Idle);
        assert_eq!(m.attempts(), 0);
    }

    #[test]
    fn confirmed_then_next_turn() {
        let mut m = machine();
        m.submit_answer().unwrap();
        let t = m.apply_score(report(86)).unwrap().clone();
        assert_eq!(t.verdict, Some(Verdict::Confirmed));
        assert_eq!(m.state(), PracticeState::TurnComplete);
    }

    #[test]
    fn correction_flow_then_pass() {
        let mut m = machine();
        m.submit_answer().unwrap();
        m.apply_score(report(60)).unwrap();
        assert_eq!(m.state(), PracticeState::NeedsCorrection);

        m.submit_answer().unwrap();
        assert_eq!(m.attempts(), 2);
        m.apply_score(report(92)).unwrap();
        assert_eq!(m.state(), PracticeState::TurnComplete);
    }

    #[test]
    fn max_attempts_forces_release() {
        let mut m = PracticeMachine::new(Thresholds {
            confirm_score: 85,
            auto_pass_score: 90,
            max_attempts: 2,
        });
        m.submit_answer().unwrap();
        m.apply_score(report(50)).unwrap();
        assert_eq!(m.state(), PracticeState::NeedsCorrection);

        m.submit_answer().unwrap(); // attempts = 2
        let t = m.apply_score(report(50)).unwrap().clone();
        assert_eq!(m.state(), PracticeState::TurnComplete);
        assert!(t.note.contains("最佳努力"));
    }

    #[test]
    fn state_after_score_is_authoritative() {
        let t = Thresholds {
            confirm_score: 85,
            auto_pass_score: 90,
            max_attempts: 3,
        };
        // 达标 → 完成
        assert_eq!(
            state_after_score(Verdict::AutoPassed, 1, &t),
            PracticeState::TurnComplete
        );
        assert_eq!(
            state_after_score(Verdict::Confirmed, 1, &t),
            PracticeState::TurnComplete
        );
        // 未达标且还有次数 → 需修改
        assert_eq!(
            state_after_score(Verdict::NeedsCorrection, 1, &t),
            PracticeState::NeedsCorrection
        );
        // 未达标但次数用尽 → 强制放行到完成（这是回放历史最容易写错的一条）
        assert_eq!(
            state_after_score(Verdict::NeedsCorrection, 3, &t),
            PracticeState::TurnComplete
        );
    }

    #[test]
    fn is_released_only_for_exhausted_failures() {
        let t = Thresholds {
            confirm_score: 85,
            auto_pass_score: 90,
            max_attempts: 3,
        };
        assert!(!is_released(Verdict::NeedsCorrection, 1, &t));
        assert!(is_released(Verdict::NeedsCorrection, 3, &t));
        assert!(!is_released(Verdict::Confirmed, 3, &t));
        assert!(!is_released(Verdict::AutoPassed, 1, &t));
    }

    #[test]
    fn rejects_invalid_transitions() {
        let mut m = machine();
        assert!(matches!(
            m.apply_score(report(90)),
            Err(StateError::InvalidTransition { .. })
        ));
        assert!(matches!(
            m.next_turn(),
            Err(StateError::InvalidTransition { .. })
        ));
        m.submit_answer().unwrap();
        assert!(matches!(
            m.submit_answer(),
            Err(StateError::InvalidTransition { .. })
        ));
    }

    #[test]
    fn undo_last_apply_score_reverts_state() {
        let mut m = machine();
        m.submit_answer().unwrap();
        m.apply_score(report(60)).unwrap();
        assert_eq!(m.state(), PracticeState::NeedsCorrection);
        assert_eq!(m.last_report().map(|r| r.total), Some(60));

        m.undo_last_apply_score();
        assert_eq!(m.state(), PracticeState::AwaitingScore);
        assert!(m.last_report().is_none());
        assert_eq!(m.history().len(), 1, "被撤销的转移不应留在历史里");

        // 撤销后这一轮仍可正常重新打分
        m.apply_score(report(95)).unwrap();
        assert_eq!(m.state(), PracticeState::TurnComplete);
    }

    #[test]
    fn undo_is_noop_when_last_is_not_apply_score() {
        let mut m = machine();
        m.submit_answer().unwrap();
        m.undo_last_apply_score(); // 最近一次是 SubmitAnswer，应无副作用
        assert_eq!(m.state(), PracticeState::AwaitingScore);
        assert_eq!(m.history().len(), 1);
        assert_eq!(m.attempts(), 1);

        m.undo_last_apply_score();
        assert_eq!(m.history().len(), 1, "空机器上的撤销同样无副作用");
    }

    #[test]
    fn cancel_submit_returns_to_previous_state() {
        let mut m = machine();
        m.submit_answer().unwrap();
        assert_eq!(m.state(), PracticeState::AwaitingScore);
        m.cancel_submit().unwrap();
        assert_eq!(m.state(), PracticeState::Idle);
        assert_eq!(m.attempts(), 0);
        assert!(m.history().is_empty());

        // 修改后重试失败：应回到 NeedsCorrection，attempts 也退回。
        m.submit_answer().unwrap();
        m.apply_score(report(60)).unwrap();
        assert_eq!(m.state(), PracticeState::NeedsCorrection);
        m.submit_answer().unwrap();
        assert_eq!(m.attempts(), 2);
        m.cancel_submit().unwrap();
        assert_eq!(m.state(), PracticeState::NeedsCorrection);
        assert_eq!(m.attempts(), 1);
        assert_eq!(m.history().len(), 2, "提交记录应被撤销");

        // 未在评分中时不可撤销。
        assert!(m.cancel_submit().is_err());
    }

    #[test]
    fn reset_from_any_state() {
        let mut m = machine();
        m.submit_answer().unwrap();
        m.apply_score(report(40)).unwrap();
        assert_eq!(m.state(), PracticeState::NeedsCorrection);
        m.reset();
        assert_eq!(m.state(), PracticeState::Idle);
        assert_eq!(m.attempts(), 0);
    }

    #[test]
    fn snapshot_is_serializable() {
        let mut m = machine();
        m.submit_answer().unwrap();
        m.apply_score(report(70)).unwrap();
        let snap = m.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("needs_correction"));
    }

    #[test]
    fn restore_preserves_state_and_continues() {
        let saved = report(60);
        let mut m = PracticeMachine::restore(
            Thresholds::default(),
            PracticeState::NeedsCorrection,
            1,
            Some(saved.clone()),
        );
        assert_eq!(m.state(), PracticeState::NeedsCorrection);
        assert_eq!(m.attempts(), 1);
        assert_eq!(m.last_report(), Some(&saved));

        // 恢复后应能继续这一轮
        m.submit_answer().unwrap();
        assert_eq!(m.state(), PracticeState::AwaitingScore);
        assert_eq!(m.attempts(), 2);
    }

    #[test]
    fn state_string_roundtrip() {
        for s in [
            PracticeState::Idle,
            PracticeState::AwaitingScore,
            PracticeState::NeedsCorrection,
            PracticeState::TurnComplete,
        ] {
            assert_eq!(PracticeState::parse(s.as_str()), Some(s));
        }
        assert_eq!(PracticeState::parse("bogus"), None);
    }
}
