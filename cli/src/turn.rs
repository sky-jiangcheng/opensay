//! 一轮练习的编排：命令行行模式唯一的一份业务链。
//!
//! 以前这条链在 `tui.rs` 与 `main.rs` 各写一遍，两份会慢慢漂移
//! （例如保存老师反馈失败时，一个提示了另一个静默吞掉）。
//! 现在只有这一份实现；全屏 TUI 已移除，行模式只负责「怎么显示」。

use opensay_app::CoachService;
use opensay_core::{
    follow_up_question, is_released, Config, MachineSnapshot, ScoreReport, SessionMode, Thresholds,
    Verdict, HINT_ROLE,
};

use opensay_model::ChatMessage;

/// 一轮练习过程中发生的事。前端据此更新界面或打印提示。
#[derive(Debug, Clone)]
pub enum TurnEvent {
    /// 流式增量文本。
    Token(String),
    /// 流式内容作废（模型说成中文，要重来一次）。
    /// 当前实现在整段回复返回后判断，不再发这条事件；行模式的处理留作流式接入用。
    #[allow(dead_code)]
    Reset,
    /// 打分报告。出现在老师反馈之前，前端自行渲染成卡片或纯文本。
    Score { report: ScoreReport, released: bool },
    /// 中文提示助手小译的话（陪练模式专用）。
    Hint(String),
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

    if let Err(e) = service.submit().await {
        on_event(TurnEvent::Notice(format!("提交失败：{e}")));
        return outcome;
    }

    // 一次交互：同时拿到打分与对方角色接话，省掉第二次推理。
    let recent = history
        .iter()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|m| {
            format!(
                "{}：{}",
                if m.role == "user" { "我" } else { "对方" },
                m.content
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let (snapshot, coach_reply) = match service.coach_turn(config, topic, answer, &recent).await {
        Ok(turn) => {
            let reply = turn.reply.clone();
            match service
                .apply_score(
                    config,
                    turn.report,
                    Some(topic.to_string()),
                    Some(answer.to_string()),
                    SessionMode::Coach,
                )
                .await
            {
                Ok(snapshot) => (snapshot, reply),
                Err(e) => {
                    if let Err(cancel) = service.cancel_submit().await {
                        on_event(TurnEvent::Notice(format!("恢复作答状态失败：{cancel}")));
                    }
                    on_event(TurnEvent::Notice(format!("打分落库失败：{e}")));
                    return outcome;
                }
            }
        }
        Err(e) => {
            if let Err(cancel) = service.cancel_submit().await {
                on_event(TurnEvent::Notice(format!("恢复作答状态失败：{cancel}")));
            }
            on_event(TurnEvent::Notice(format!("打分失败：{e}")));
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

    if snapshot.state != opensay_core::PracticeState::TurnComplete {
        outcome.finished = false;
        // 本轮没过关也要给中文提示：这是最需要「用中文讲清楚」的时刻。
        emit_chinese_hint(service, config, topic, answer, &mut on_event).await;
        return outcome;
    }

    outcome.finished = true;

    // 老师接话已经随打分一起回来：不再发第二次对话请求，直接显示。
    let coach_reply = coach_reply.trim().to_string();
    if coach_reply.is_empty() {
        history.pop();
        on_event(TurnEvent::Notice(
            "老师没有接话，本轮只保留评分。".to_string(),
        ));
    } else {
        on_event(TurnEvent::Token(coach_reply.clone()));
        if let Err(e) = service
            .record_message("assistant".to_string(), coach_reply.clone())
            .await
        {
            on_event(TurnEvent::Notice(format!("保存老师反馈失败：{e}")));
        }
        history.push(ChatMessage::assistant(coach_reply.clone()));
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

/// 助力模式一轮里发生的事。前端据此更新界面或打印提示。
#[derive(Debug, Clone)]
pub enum BoostEvent {
    /// 更优表达（已去首尾空白；为空时不发）。
    Upgrade(String),
    /// 对方角色的续聊回复（已去首尾空白）。
    Reply(String),
    /// 系统提示（失败原因等）。
    Notice(String),
}

/// 助力模式一轮的结果。
#[derive(Debug, Clone, Default)]
pub struct BoostOutcome {
    /// 更优表达；模型没给时为空。
    pub upgrade: String,
    /// 对方回复；模型没给时为空。
    pub reply: String,
    /// 对方是否真的回了话。为 `false` 时上下文不推进。
    pub replied: bool,
}

/// 跑完一轮助力对话：落库用户消息 → 一次调用拿到更优表达与续聊回复 → 落库并推进上下文。
///
/// 与 `run_turn` 一样只有这一份实现，行模式只负责「怎么显示」。
/// 助力模式不推进练习状态机，只维护对话上下文。
/// 更优表达用独立的 `upgrade` 角色落库，恢复会话时不会混进对话上下文。
pub async fn run_boost<F>(
    service: &CoachService,
    config: &Config,
    text: &str,
    history: &mut Vec<ChatMessage>,
    mut on_event: F,
) -> BoostOutcome
where
    F: FnMut(BoostEvent),
{
    let mut outcome = BoostOutcome::default();

    if let Err(e) = service
        .record_message("user".to_string(), text.to_string())
        .await
    {
        on_event(BoostEvent::Notice(format!("保存消息失败：{e}")));
    }

    // 助力模式：更优表达与续聊回复合并成一次调用，两件事同时回来。
    match service
        .boost_chat(config, history.clone(), text, SessionMode::Boost)
        .await
    {
        Ok(pair) => {
            let upgrade = pair.upgrade.trim().to_string();
            let reply = pair.reply.trim().to_string();

            if !upgrade.is_empty() {
                if let Err(e) = service
                    .record_message("upgrade".to_string(), upgrade.clone())
                    .await
                {
                    on_event(BoostEvent::Notice(format!("保存更优表达失败：{e}")));
                }
                on_event(BoostEvent::Upgrade(upgrade.clone()));
            }

            if reply.is_empty() {
                on_event(BoostEvent::Notice("对方没有回复".to_string()));
            } else {
                if let Err(e) = service
                    .record_message("assistant".to_string(), reply.clone())
                    .await
                {
                    on_event(BoostEvent::Notice(format!("保存老师回复失败：{e}")));
                }
                on_event(BoostEvent::Reply(reply.clone()));
                history.push(ChatMessage::user(text.to_string()));
                history.push(ChatMessage::assistant(reply.clone()));
                outcome.replied = true;
            }

            outcome.upgrade = upgrade;
            outcome.reply = reply;
        }
        Err(e) => on_event(BoostEvent::Notice(format!("对话失败：{e}"))),
    }

    outcome
}

/// 渲染打分报告为纯文本。行模式用它；桌面端另有卡片渲染。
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

/// 判定的中文文案。行模式与会话列表共用一份。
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
