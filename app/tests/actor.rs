//! Actor 的集成测试：消息串行、落库、恢复。

use opensay_app::{CoachHandle, PersistMeta};
use opensay_core::{DimensionScore, PracticeState, ScoreReport, Thresholds};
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
    }
}

fn meta() -> PersistMeta {
    PersistMeta {
        topic: "Describe your hometown".to_string(),
        answer: "My hometown is a small city.".to_string(),
        model_id: "qwen2.5:7b".to_string(),
        config_version: "1.0.0".to_string(),
    }
}

#[tokio::test]
async fn full_turn_through_actor() {
    let coach = handle();
    assert_eq!(
        coach.snapshot().await.unwrap().state,
        PracticeState::Idle
    );

    let snap = coach.submit().await.unwrap();
    assert_eq!(snap.state, PracticeState::AwaitingScore);
    assert_eq!(snap.attempts, 1);

    let snap = coach.apply_score(report(95), meta()).await.unwrap();
    assert_eq!(snap.state, PracticeState::TurnComplete);

    let snap = coach.next_turn().await.unwrap();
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
        .start_session("topic".to_string(), "1.0.0".to_string())
        .await
        .unwrap();
    assert!(session.id.starts_with("ses_"));

    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();

    let snap = coach.snapshot().await.unwrap();
    assert_eq!(snap.state, PracticeState::NeedsCorrection);
    assert_eq!(snap.attempts, 1);

    // 模拟重启后从库里恢复
    let restored = coach.restore(session.id.clone()).await.unwrap();
    assert_eq!(restored.state, PracticeState::NeedsCorrection);
    assert_eq!(restored.attempts, 1);
}

#[tokio::test]
async fn cancel_submit_then_retry() {
    let coach = handle();
    let session = coach
        .start_session("topic".to_string(), "1.0.0".to_string())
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
}

#[tokio::test]
async fn restore_rebuilds_round_history_and_messages() {
    let coach = handle();
    let session = coach
        .start_session("Describe your weekend".to_string(), "1.0.0".to_string())
        .await
        .unwrap();

    coach.submit().await.unwrap();
    coach.apply_score(report(60), meta()).await.unwrap();
    coach.submit().await.unwrap();
    let snap = coach.apply_score(report(95), meta()).await.unwrap();
    assert_eq!(snap.round, 1);
    assert_eq!(snap.state, PracticeState::TurnComplete);

    let snap = coach.next_turn().await.unwrap();
    assert_eq!(snap.round, 2);
    assert_eq!(snap.state, PracticeState::Idle);

    coach
        .record_message("assistant".to_string(), "Ready for the next topic?".to_string())
        .await
        .unwrap();

    let history = coach
        .session_history(session.id.clone())
        .await
        .unwrap();
    assert_eq!(history.turns.len(), 2);
    assert_eq!(history.scores.len(), 2);
    assert_eq!(history.messages.len(), 3, "两次作答 + 一条老师回复");

    let restored = coach.restore(session.id).await.unwrap();
    assert_eq!(restored.round, 2);
    assert_eq!(restored.state, PracticeState::Idle);
    assert!(
        restored.history.len() >= 6,
        "恢复后轨迹应由落库记录重建，实际 {} 条",
        restored.history.len()
    );
}

#[tokio::test]
async fn low_score_turns_via_actor() {
    let coach = handle();
    coach
        .start_session("t".to_string(), "1.0.0".to_string())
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
