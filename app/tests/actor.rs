//! Actor 的集成测试：消息串行、落库、恢复。

use opensay_app::{CoachHandle, PersistMeta};
use opensay_core::{
    DimensionScore, Language, PracticeAction, PracticeState, ScoreReport, SessionFilter,
    SessionMode, SessionSort, Thresholds, UiLanguage, Verdict,
};
use opensay_store::SqliteRepo;

fn handle() -> CoachHandle {
    let repo = SqliteRepo::open(":memory:").expect("内存库");
    CoachHandle::spawn(Box::new(repo), Thresholds::default())
}

fn report(total: u8) -> ScoreReport {
    ScoreReport {
        dimensions: vec![DimensionScore {
            name: "语法".to_string(),
            score: total,
            weight: 0.3,
            comment: None,
        }],
        total,
        comments: vec![],
        ..Default::default()
    }
}

fn meta() -> PersistMeta {
    PersistMeta {
        topic: "Describe your hometown".to_string(),
        answer: "My hometown is a small city.".to_string(),
        model_id: "qwen2.5:7b".to_string(),
        config_version: "1.0.0".to_string(),
        role: None,
        mode: SessionMode::Coach,
        target_language: Language::En,
        ui_language: UiLanguage::ZhCn,
    }
}

#[tokio::test]
async fn mistakes_include_topic_and_last_score() {
    let coach = handle();
    let service =
        opensay_app::CoachService::new(opensay_model::OpenAiClient::new().unwrap(), coach.clone());

    coach
        .start_session(
            "Mistake topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let items = service.list_mistakes(85, 10).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].topic, "Mistake topic");
    assert_eq!(items[0].score.as_ref().unwrap().total, 60);
}

#[tokio::test]
async fn progress_overview_aggregates_recent_sessions() {
    let coach = handle();
    let service =
        opensay_app::CoachService::new(opensay_model::OpenAiClient::new().unwrap(), coach.clone());

    for (topic, total) in [("First topic", 60u8), ("Second topic", 90u8)] {
        coach
            .start_session(
                topic.to_string(),
                "1.0.0".to_string(),
                None,
                SessionMode::Coach,
                Language::En,
                UiLanguage::ZhCn,
            )
            .await
            .unwrap();
        coach.submit().await.unwrap();
        coach.apply_score(report(total), meta()).await.unwrap();
    }

    let overview = service.progress_overview(50).await.unwrap();
    assert_eq!(overview.sessions, 2);
    assert_eq!(overview.turns, 2);
    assert_eq!(overview.scores.len(), 2);
    let totals: Vec<u8> = overview.scores.iter().map(|s| s.total).collect();
    assert!(totals.contains(&60) && totals.contains(&90));
    assert_eq!(overview.scores[0].dimensions[0].name, "语法");
}

#[tokio::test]
async fn full_turn_through_actor() {
    let coach = handle();
    assert_eq!(coach.snapshot().await.unwrap().state, PracticeState::Idle);

    let snap = coach.submit().await.unwrap();
    assert_eq!(snap.state, PracticeState::AwaitingScore);
    assert_eq!(snap.attempts, 1);

    let snap = coach.apply_score(report(95), meta()).await.unwrap();
    assert_eq!(snap.state, PracticeState::TurnComplete);

    let snap = coach.next_turn(None).await.unwrap();
    assert_eq!(snap.state, PracticeState::Idle);
    assert_eq!(snap.attempts, 0);
}

#[tokio::test]
async fn rejected_transition_is_reported() {
    let coach = handle();
    let err = coach.apply_score(report(90), meta()).await.unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("非法状态转移"), "实际错误: {msg}");
}

#[tokio::test]
async fn start_session_then_restore() {
    let coach = handle();
    let session = coach
        .start_session(
            "topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    assert!(session.id.starts_with("ses_"));

    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    // 陪练单次提交即放行：未达标也进入本轮完成，由教练直接给反馈。
    let snap = coach.snapshot().await.unwrap();
    assert_eq!(snap.state, PracticeState::TurnComplete);
    assert_eq!(snap.attempts, 1);

    // 模拟重启后从库里恢复：本轮已完成，恢复时直接进入下一轮。
    let restored = coach.restore(session.id.clone()).await.unwrap();
    assert_eq!(restored.state, PracticeState::Idle);
    assert_eq!(restored.attempts, 0);
    assert_eq!(restored.round, 2);
}

#[tokio::test]
async fn cancel_submit_then_retry() {
    let coach = handle();
    let session = coach
        .start_session(
            "topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    coach.submit().await.unwrap();
    let rolled = coach.cancel_submit().await.unwrap();
    assert_eq!(rolled.state, PracticeState::Idle);
    assert_eq!(rolled.attempts, 0);

    // 撤销后可以直接重试，不需要新建会话。
    coach.submit().await.unwrap();
    let snap = coach.apply_score(report(95), meta()).await.unwrap();
    assert_eq!(snap.state, PracticeState::TurnComplete);

    let restored = coach.restore(session.id).await.unwrap();
    assert_eq!(restored.round, 2, "完成后恢复应进入下一轮");
    assert_eq!(restored.prompt, "topic");
}

#[tokio::test]
async fn restore_rebuilds_round_history_and_messages() {
    let coach = handle();
    let session = coach
        .start_session(
            "Describe your weekend".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    coach.submit().await.unwrap();
    let snap = coach.apply_score(report(60), meta()).await.unwrap();
    assert_eq!(snap.round, 1);
    assert_eq!(snap.state, PracticeState::TurnComplete);

    let snap = coach
        .next_turn(Some("What did you do last weekend?".to_string()))
        .await
        .unwrap();
    assert_eq!(snap.round, 2);
    assert_eq!(snap.state, PracticeState::Idle);
    assert_eq!(snap.prompt, "What did you do last weekend?");

    coach
        .record_message(
            "assistant".to_string(),
            "Ready for the next topic?".to_string(),
        )
        .await
        .unwrap();

    let history = coach.session_history(session.id.clone()).await.unwrap();
    assert_eq!(history.turns.len(), 2);
    assert_eq!(history.turns[1].prompt, "What did you do last weekend?");
    assert_eq!(history.scores.len(), 1);
    assert_eq!(history.messages.len(), 2, "一次作答 + 一条老师回复");

    let restored = coach.restore(session.id).await.unwrap();
    assert_eq!(restored.round, 2);
    assert_eq!(restored.state, PracticeState::Idle);
    assert_eq!(restored.prompt, "What did you do last weekend?");
    assert!(
        restored.history.len() >= 4,
        "恢复后轨迹应由落库记录重建，实际 {} 条",
        restored.history.len()
    );
}

/// 重置必须落库：重启后恢复出来的仍是「待作答」，而不是被重置掉的那一轮。
#[tokio::test]
async fn reset_is_persisted_and_survives_restore() {
    let coach = handle();
    let session = coach
        .start_session(
            "Describe your weekend".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    coach.submit().await.unwrap();
    let snap = coach.apply_score(report(60), meta()).await.unwrap();
    assert_eq!(snap.state, PracticeState::TurnComplete);

    let snap = coach.reset().await.unwrap();
    assert_eq!(snap.state, PracticeState::Idle);

    // 从库里恢复：重置必须已经落库，否则这里会读回 TurnComplete。
    let restored = coach.restore(session.id).await.unwrap();
    assert_eq!(
        restored.state,
        PracticeState::Idle,
        "重置未落库：恢复后状态应仍为待作答"
    );
}

/// 「次数用尽强制放行」的轮次，回放历史时必须是 turn_complete 而不是 needs_correction。
#[tokio::test]
async fn exhausted_attempts_replay_as_turn_complete() {
    let repo = SqliteRepo::open(":memory:").expect("内存库");
    let coach = CoachHandle::spawn(
        Box::new(repo),
        Thresholds {
            confirm_score: 85,
            auto_pass_score: 90,
            max_attempts: 2,
        },
    );
    let session = coach
        .start_session(
            "Describe your weekend".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    coach.submit().await.unwrap();
    coach.apply_score(report(50), meta()).await.unwrap();
    coach.submit().await.unwrap();
    let snap = coach.apply_score(report(50), meta()).await.unwrap();
    assert_eq!(
        snap.state,
        PracticeState::TurnComplete,
        "次数用尽应强制放行"
    );

    let restored = coach.restore(session.id).await.unwrap();
    // 恢复时若上一轮已完成会新开一轮，轨迹末尾还有一条 NextTurn；
    // 这里要断言的是「打分」那一条转移的目标状态。
    let scored = restored
        .history
        .iter()
        .rev()
        .find(|t| t.action == PracticeAction::ApplyScore)
        .expect("回放轨迹里应有打分转移");
    assert_eq!(
        scored.to,
        PracticeState::TurnComplete,
        "放行轮次回放成 needs_correction 说明回放逻辑没有用权威规则"
    );
    assert_eq!(scored.verdict, Some(Verdict::NeedsCorrection));
}

#[tokio::test]
async fn low_score_turns_via_actor() {
    let coach = handle();
    coach
        .start_session(
            "t".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let low = coach.low_score_turns(85, 10).await.unwrap();
    assert_eq!(low.len(), 1);
}

#[tokio::test]
async fn thresholds_update_changes_verdict() {
    let coach = handle();
    // 收紧阈值：88 分不再算通过
    coach
        .set_thresholds(Thresholds {
            confirm_score: 90,
            auto_pass_score: 95,
            max_attempts: 3,
        })
        .await
        .unwrap();

    coach.submit().await.unwrap();
    let snap = coach.apply_score(report(88), meta()).await.unwrap();
    assert_eq!(snap.state, PracticeState::NeedsCorrection);
}

#[tokio::test]
async fn rename_session_reflects_in_list_and_restore() {
    let coach = handle();
    let session = coach
        .start_session(
            "old topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(95), meta()).await.unwrap();

    let renamed = coach
        .rename_session(session.id.clone(), "  new topic  ".to_string())
        .await
        .unwrap();
    assert_eq!(renamed.id, session.id);
    assert_eq!(renamed.topic, "new topic");

    let listed = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(listed[0].topic, "new topic");

    // 恢复仍指向同一个会话，轮次连续。
    let restored = coach.restore(session.id.clone()).await.unwrap();
    assert_eq!(restored.round, 2);

    // 空话题被拒绝，标题保持不变。
    let err = coach
        .rename_session(session.id.clone(), "   ".to_string())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("话题不能为空"), "实际: {err}");
    let listed = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(listed[0].topic, "new topic");
}

#[tokio::test]
async fn search_sessions_via_actor() {
    let coach = handle();
    let first = coach
        .start_session(
            "Describe your hometown".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    let second = coach
        .start_session(
            "Describe your weekend".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    let hits = coach
        .search_sessions(
            "describe".to_string(),
            10,
            SessionSort::Recent,
            SessionFilter::All,
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().any(|s| s.id == first.id));
    assert!(hits.iter().any(|s| s.id == second.id));

    let limited = coach
        .search_sessions(
            "DESCRIBE".to_string(),
            1,
            SessionSort::Recent,
            SessionFilter::All,
        )
        .await
        .unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].id, second.id, "最近开始的优先");

    let none = coach
        .search_sessions(
            "food".to_string(),
            10,
            SessionSort::Recent,
            SessionFilter::All,
        )
        .await
        .unwrap();
    assert!(none.is_empty());
}

#[tokio::test]
async fn export_session_markdown_and_json() {
    let coach = handle();
    let session = coach
        .start_session(
            "Describe your hometown".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let md = coach
        .export_session(session.id.clone(), "markdown".to_string())
        .await
        .unwrap();
    assert!(md.filename.ends_with(".md"), "实际文件名: {}", md.filename);
    assert!(md.content.contains("Describe your hometown"));
    assert!(md.content.contains("My hometown is a small city."));
    assert!(md.content.contains("60 分"));
    assert!(md.content.contains("需要修改"));

    let json = coach
        .export_session(session.id.clone(), "json".to_string())
        .await
        .unwrap();
    assert!(json.filename.ends_with(".json"));
    assert!(json.content.contains(&session.id));
    assert!(json.content.contains("\"total\": 60"));
    assert!(json.content.contains("\"role\": \"user\""));

    let err = coach
        .export_session(session.id.clone(), "pdf".to_string())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("不支持的导出格式"), "实际: {err}");
}

#[tokio::test]
async fn delete_session_removes_record_and_resets_current_context() {
    let coach = handle();
    let doomed = coach
        .start_session(
            "doomed".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let kept = coach
        .start_session(
            "kept".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(95), meta()).await.unwrap();

    // 删除非当前会话：列表只留下另一个，恢复被删的会报错。
    coach.delete_session(doomed.id.clone()).await.unwrap();
    let listed = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, kept.id);

    let err = coach.restore(doomed.id.clone()).await.unwrap_err();
    assert!(err.to_string().contains("记录不存在"), "实际: {err}");
    let history = coach.session_history(doomed.id.clone()).await.unwrap();
    assert!(history.turns.is_empty());
    assert!(history.messages.is_empty());
    assert!(history.scores.is_empty());

    // 删除当前会话：状态机与上下文一起清空。
    coach.delete_session(kept.id.clone()).await.unwrap();
    let snap = coach.snapshot().await.unwrap();
    assert_eq!(snap.state, PracticeState::Idle);
    assert_eq!(snap.round, 1);
    assert_eq!(snap.attempts, 0);
    assert!(coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap()
        .is_empty());

    let err = coach.delete_session(kept.id).await.unwrap_err();
    assert!(err.to_string().contains("记录不存在"), "实际: {err}");
}

#[tokio::test]
async fn pin_session_via_actor_orders_first() {
    let coach = handle();
    let older = coach
        .start_session(
            "alpha topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    let newer = coach
        .start_session(
            "beta topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    // 默认最近优先：后创建的在前。
    let recent = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(recent[0].id, newer.id);

    // 置顶较早的会话后，它排到最前。
    let pinned = coach
        .set_session_pinned(older.id.clone(), true)
        .await
        .unwrap();
    assert!(pinned.pinned);
    let recent = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(recent[0].id, older.id);
    assert!(recent[0].pinned);

    // 最早优先时置顶仍第一，其余按时间正序。
    let oldest = coach
        .list_sessions(10, SessionSort::Oldest, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(oldest[0].id, older.id);
    assert_eq!(oldest[1].id, newer.id);

    // 按名称：alpha 在 beta 前。
    let by_topic = coach
        .list_sessions(10, SessionSort::Topic, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(by_topic[0].id, older.id);
    assert_eq!(by_topic[1].id, newer.id);

    // 取消置顶后回到普通顺序。
    coach
        .set_session_pinned(older.id.clone(), false)
        .await
        .unwrap();
    let recent = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(recent[0].id, newer.id);
    assert!(!recent[0].pinned);

    // 缺失会话返回 NotFound。
    let err = coach
        .set_session_pinned("ses_missing".to_string(), true)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("记录不存在"), "实际: {err}");
}

#[tokio::test]
async fn filter_sessions_via_actor() {
    let coach = handle();
    coach
        .start_session(
            "good session".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(95), meta()).await.unwrap();

    let low = coach
        .start_session(
            "low session".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let flagged = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::LowScore(85))
        .await
        .unwrap();
    assert_eq!(flagged.len(), 1);
    assert_eq!(flagged[0].id, low.id);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let recent = coach
        .list_sessions(
            10,
            SessionSort::Recent,
            SessionFilter::Since(now - 7 * 86_400_000),
        )
        .await
        .unwrap();
    assert_eq!(recent.len(), 2);

    let searched = coach
        .search_sessions(
            "low".to_string(),
            10,
            SessionSort::Recent,
            SessionFilter::LowScore(85),
        )
        .await
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, low.id);
}

#[tokio::test]
async fn pin_current_session_keeps_state_and_survives_restore() {
    let coach = handle();
    let session = coach
        .start_session(
            "pinned topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let pinned = coach
        .set_session_pinned(session.id.clone(), true)
        .await
        .unwrap();
    assert!(pinned.pinned);

    // 置顶只改列表属性，不影响当前练习状态。
    let snap = coach.snapshot().await.unwrap();
    assert_eq!(snap.state, PracticeState::TurnComplete);
    assert_eq!(snap.attempts, 1);

    let restored = coach.restore(session.id.clone()).await.unwrap();
    // 本轮已完成，恢复时直接进入下一轮。
    assert_eq!(restored.state, PracticeState::Idle);
    assert_eq!(restored.attempts, 0);
    assert_eq!(restored.round, 2);

    let listed = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].pinned);
}

#[tokio::test]
async fn pinned_filter_via_actor() {
    let coach = handle();
    let pinned = coach
        .start_session(
            "pinned one".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    let plain = coach
        .start_session(
            "plain one".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();
    coach
        .set_session_pinned(pinned.id.clone(), true)
        .await
        .unwrap();

    let only_pinned = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::Pinned)
        .await
        .unwrap();
    assert_eq!(only_pinned.len(), 1);
    assert_eq!(only_pinned[0].id, pinned.id);

    let searched = coach
        .search_sessions(
            "one".to_string(),
            10,
            SessionSort::Recent,
            SessionFilter::Pinned,
        )
        .await
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, pinned.id);

    // 取消置顶后筛不到，但普通列表仍有两条。
    coach
        .set_session_pinned(pinned.id.clone(), false)
        .await
        .unwrap();
    assert!(coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::Pinned)
        .await
        .unwrap()
        .is_empty());

    let all = coach
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().any(|s| s.id == pinned.id));
    assert!(all.iter().any(|s| s.id == plain.id));
}

#[tokio::test]
async fn get_session_returns_metadata() {
    let coach = handle();
    let session = coach
        .start_session(
            "metadata topic".to_string(),
            "1.0.0".to_string(),
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .await
        .unwrap();

    let got = coach.get_session(session.id.clone()).await.unwrap();
    assert_eq!(got.topic, "metadata topic");
    assert!(!got.pinned);
    assert!(coach.get_session("missing".to_string()).await.is_err());
}

#[tokio::test]
async fn filter_combines_with_search_and_sort() {
    let coach = handle();
    for (topic, total) in [("low alpha", 60u8), ("low beta", 70), ("high alpha", 95)] {
        coach
            .start_session(
                topic.to_string(),
                "1.0.0".to_string(),
                None,
                SessionMode::Coach,
                Language::En,
                UiLanguage::ZhCn,
            )
            .await
            .unwrap();
        coach.submit().await.unwrap();
        coach.apply_score(report(total), meta()).await.unwrap();
    }

    // 关键词 + 低分筛选。
    let searched = coach
        .search_sessions(
            "alpha".to_string(),
            10,
            SessionSort::Recent,
            SessionFilter::LowScore(85),
        )
        .await
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].topic, "low alpha");

    // 低分筛选 + 名称排序。
    let by_topic = coach
        .list_sessions(10, SessionSort::Topic, SessionFilter::LowScore(85))
        .await
        .unwrap();
    assert_eq!(by_topic.len(), 2);
    assert_eq!(by_topic[0].topic, "low alpha");
    assert_eq!(by_topic[1].topic, "low beta");

    // 低分筛选 + 最早排序 + limit。
    let limited = coach
        .list_sessions(1, SessionSort::Oldest, SessionFilter::LowScore(85))
        .await
        .unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].topic, "low alpha");
}
