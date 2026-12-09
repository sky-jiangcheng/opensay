//! 一轮练习的编排：TUI 与行模式共用的业务链。
//!
//! 以前这条链在 `tui.rs` 与 `main.rs` 各写一遍，两份会慢慢漂移
//! （例如保存老师反馈失败时，一个提示了另一个静默吞掉）。
//! 现在只有这一份实现，两个前端只负责「怎么显示」。

use opensay_app::{CoachService, StreamEvent};
use opensay_core::{
    coach_feedback_prompt, follow_up_question, is_released, Config, MachineSnapshot, ScoreReport,
    SessionMode, Thresholds, Verdict, HINT_ROLE,
};

use opensay_model::ChatMessage;

/// 一轮练习过程中发生的事。前端据此更新界面或打印提示。
#[derive(Debug, Clone)]
pub enum TurnEvent {
    /// 状态提示。字段为 `None` 表示该项不变。
    Status {
        hint: Option<String>,
        busy: Option<bool>,
        state: Option<String>,
        attempts: Option<String>,
    },
    /// 流式增量文本。
    Token(String),
    /// 流式内容作废（模型说成中文，要重来一次）。
    Reset,
    /// 打分报告。出现在老师反馈之前，前端自行渲染成卡片或纯文本。
    Score { report: ScoreReport, released: bool },
    /// 中文提示助手小译的话（陪练模式专用）。
    Hint(String),
    /// 下一轮的问题。前端用它更新话题栏。
    Prompt(String),
    /// 系统提示（失败原因等）。
    Notice(String),
}

/// 一轮练习的结果。
#[derive(Debug, Clone, Default)]
pub struct TurnOutcome {
    /// 打分后的快照；提交或打分失败时为 `None`。
    pub snapshot: Option<MachineSnapshot>,
    /// 评分报告。
    pub report: Option<ScoreReport>,
    /// 是否属于「次数用尽后的最佳努力放行」。
    pub released: bool,
    /// 老师回复全文。
    pub coach_reply: String,
    /// 下一轮的问题。
    pub next_prompt: String,
    /// 本轮是否已经结束（进入下一轮或需要修改）。
    pub finished: bool,
}

/// 跑完一轮：提交 → 打分 → 老师反馈 → 落库 → 取追问 → 进入下一轮。
///
/// `history` 会被就地更新（追加用户反馈与老师回复）。
/// 打分失败时会撤销提交，让用户可以直接重试，不必新建会话。
pub async fn run_turn<F>(
    service: &CoachService,
    config: &Config,
    topic: &str,
    session_topic: &str,
    answer: &str,
    history: &mut Vec<ChatMessage>,
    mut on_event: F,
) -> TurnOutcome
where
    F: FnMut(TurnEvent),
{
    let mut outcome = TurnOutcome::default();

    on_event(TurnEvent::Status {
        hint: Some("评分中…".to_string()),
        busy: Some(true),
        state: None,
        attempts: None,
    });

    if let Err(e) = service.submit().await {
        on_event(TurnEvent::Notice(format!("提交失败：{e}")));
        on_event(TurnEvent::Status {
            hint: Some("输入回答".to_string()),
            busy: Some(false),
            state: None,
            attempts: None,
        });
        return outcome;
    }

    let snapshot = match service
        .score_answer(
            config,
            topic.to_string(),
            answer.to_string(),
            SessionMode::Coach,
        )
        .await
    {
        Ok(s) => s,
        Err(e) => {
            // 打分失败时撤销本次提交，否则状态机会停在 awaiting_score。
            if let Err(cancel) = service.cancel_submit().await {
                on_event(TurnEvent::Notice(format!("恢复作答状态失败：{cancel}")));
            }
            on_event(TurnEvent::Notice(format!("打分失败：{e}")));
            on_event(TurnEvent::Status {
                hint: Some("输入回答".to_string()),
                busy: Some(false),
                state: None,
                attempts: None,
            });
            return outcome;
        }
    };

    let thresholds = &config.correction.thresholds;
    let verdict = snapshot
        .last_report
        .as_ref()
        .map(|r| r.verdict(thresholds))
        .unwrap_or(Verdict::NeedsCorrection);
    let released = is_released(verdict, snapshot.attempts, thresholds);

    outcome.snapshot = Some(snapshot.clone());
    outcome.report = snapshot.last_report.clone();
    outcome.released = released;

    // 报告先于老师反馈呈现，顺序与用户预期一致。
    if let Some(report) = snapshot.last_report.as_ref() {
        on_event(TurnEvent::Score {
            report: report.clone(),
            released,
        });
    }

    on_event(TurnEvent::Status {
        state: Some(state_text(snapshot.state).to_string()),
        attempts: Some(format!("{}/{}", snapshot.attempts, snapshot.max_attempts)),
        hint: None,
        busy: None,
    });

    if snapshot.state != opensay_core::PracticeState::TurnComplete {
        outcome.finished = false;
        // 本轮没过关也要给中文提示：这是最需要「用中文讲清楚」的时刻。
        emit_chinese_hint(service, config, topic, answer, &mut on_event).await;
        on_event(TurnEvent::Status {
            hint: Some("输入回答".to_string()),
            busy: Some(false),
            state: None,
            attempts: None,
        });
        return outcome;
    }

    outcome.finished = true;

    on_event(TurnEvent::Status {
        hint: Some("老师反馈中…".to_string()),
        state: None,
        attempts: None,
        busy: None,
    });

    let feedback = snapshot
        .last_report
        .as_ref()
        .map(|report| {
            coach_feedback_prompt(
                topic,
                answer,
                report,
                config.app.language,
                config.app.ui_language,
            )
        })
        .unwrap_or_else(|| format!("当前问题：{topic}\n我的回答：{answer}"));
    history.push(ChatMessage::user(feedback));

    let mut streamed = String::new();
    let mut coach_reply = String::new();
    match service
        .chat_stream(config, history.clone(), SessionMode::Coach, |event| match event {
            StreamEvent::Token(delta) => {
                streamed.push_str(delta);
                on_event(TurnEvent::Token(delta.to_string()));
            }
            StreamEvent::Reset => {
                streamed.clear();
                on_event(TurnEvent::Reset);
            }
        })
        .await
    {
        Ok(text) => {
            let text = if text.trim().is_empty() {
                streamed
            } else {
                text
            };
            if text.trim().is_empty() {
                history.pop();
            } else {
                // 老师反馈落库，保证导出/恢复时对话完整。
                if let Err(e) = service
                    .record_message("assistant".to_string(), text.clone())
                    .await
                {
                    on_event(TurnEvent::Notice(format!("保存老师反馈失败：{e}")));
                }
                coach_reply = text.clone();
                history.push(ChatMessage::assistant(text));
            }
        }
        Err(e) => {
            history.pop();
            on_event(TurnEvent::Notice(format!("对话失败：{e}")));
        }
    }

    outcome.coach_reply = coach_reply.clone();

    // 老师的英语回话说完了，再由小译用中文补一句提示。
    emit_chinese_hint(service, config, topic, answer, &mut on_event).await;

    let next_prompt = follow_up_question(&coach_reply).unwrap_or_else(|| session_topic.to_string());
    match service.next_turn(Some(next_prompt.clone())).await {
        Ok(next) => {
            let prompt = if next.prompt.trim().is_empty() {
                next_prompt
            } else {
                next.prompt
            };
            outcome.next_prompt = prompt.clone();
            on_event(TurnEvent::Prompt(prompt.clone()));
            if released {
                on_event(TurnEvent::Notice(
                    "已达最大修改次数，本轮未达标放行，已进入下一轮。".to_string(),
                ));
            }
            on_event(TurnEvent::Notice(format!("当前问题：{prompt}")));
        }
        Err(e) => {
            on_event(TurnEvent::Notice(format!("进入下一轮失败：{e}")));
        }
    }

    on_event(TurnEvent::Status {
        hint: Some("输入回答".to_string()),
        busy: Some(false),
        state: None,
        attempts: None,
    });

    outcome
}

/// 生成中文提示并落库；失败只提示一句，不打断这一轮。
///
/// 中文提示是陪练里的第二个角色（小译）说的话：对方角色讲英语，
/// 她讲中文。落库用独立的角色标识，恢复会话时不会混进英语上下文。
async fn emit_chinese_hint<F>(
    service: &CoachService,
    config: &Config,
    topic: &str,
    answer: &str,
    on_event: &mut F,
) where
    F: FnMut(TurnEvent),
{
    match service.coach_hint(config, topic, answer).await {
        Ok(hint) if !hint.trim().is_empty() => {
            on_event(TurnEvent::Hint(hint.clone()));
            if let Err(e) = service.record_message(HINT_ROLE.to_string(), hint).await {
                on_event(TurnEvent::Notice(format!("保存中文提示失败：{e}")));
            }
        }
        Ok(_) => {}
        Err(e) => on_event(TurnEvent::Notice(format!("生成中文提示失败：{e}"))),
    }
}

/// 把快照里的状态渲染成「状态 / 次数」提示行。
pub fn state_line(snapshot: &MachineSnapshot) -> (String, String) {
    (
        state_text(snapshot.state).to_string(),
        format!("{}/{}", snapshot.attempts, snapshot.max_attempts),
    )
}

/// 渲染打分报告为纯文本。TUI 与行模式共用同一份文案。
pub fn report_text(report: &ScoreReport, thresholds: &Thresholds, released: bool) -> String {
    let mut out = String::from("打分结果：\n");
    for d in &report.dimensions {
        out.push_str(&format!(
            "  {:<12} {:>3}  (权重 {:.0}%)\n",
            d.name,
            d.score,
            d.weight * 100.0
        ));
        if let Some(c) = &d.comment {
            out.push_str(&format!("              {c}\n"));
        }
    }
    out.push_str(&format!(
        "  总分 {} · {}",
        report.total,
        if released {
            "未达标放行"
        } else {
            verdict_text(report.verdict(thresholds))
        }
    ));
    for c in &report.comments {
        out.push_str(&format!("\n  · {c}"));
    }
    out
}

/// 判定的中文文案。行模式、TUI、会话列表共用一份。
pub fn verdict_text(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::NeedsCorrection => "需修改",
        Verdict::Confirmed => "通过",
        Verdict::AutoPassed => "自动放行",
    }
}

/// 练习状态的中文文案。
pub fn state_text(state: opensay_core::PracticeState) -> &'static str {
    match state {
        opensay_core::PracticeState::Idle => "待作答",
        opensay_core::PracticeState::AwaitingScore => "等待打分",
        opensay_core::PracticeState::NeedsCorrection => "需修改",
        opensay_core::PracticeState::TurnComplete => "本轮完成",
    }
}
