//! SQLite 仓储的集成测试：覆盖落库、恢复、错题本。

use opensay_core::{
    DimensionScore, PracticeMachine, PracticeState, ScoreRecord, ScoreReport, SessionRepo,
    Thresholds, TurnRecord, Verdict,
};
use opensay_store::SqliteRepo;

fn repo() -> SqliteRepo {
    SqliteRepo::open(":memory:").expect("内存库应能打开")
}

fn make_score(turn_id: &str, attempt: u32, total: u8, at: i64) -> ScoreRecord {
    ScoreRecord {
        id: format!("scr_{turn_id}_{attempt}"),
        turn_id: turn_id.to_string(),
        attempt,
        total,
        verdict: if total >= 85 {
            Verdict::Confirmed
        } else {
            Verdict::NeedsCorrection
        },
        dimensions: vec![DimensionScore {
            name: "语法".to_string(),
            score: total,
            weight: 0.3,
            comment: None,
        }],
        model_id: "qwen2.5:7b".to_string(),
        created_at: at,
    }
}

#[test]
fn session_turn_and_score_roundtrip() {
    let mut r = repo();
    let session = r.create_session("Describe your hometown", "1.0.0", 1_000).unwrap();
    assert!(session.id.starts_with("ses_"));

    let turn = r.create_turn(&session.id, 1, "Part 1", 1_001).unwrap();
    assert_eq!(turn.state, PracticeState::Idle);
    assert_eq!(turn.attempts, 0);

    r.save_turn_state(&turn.id, PracticeState::AwaitingScore, 1).unwrap();
    r.append_score(&make_score(&turn.id, 1, 60, 1_002)).unwrap();

    assert_eq!(r.score_count(&turn.id).unwrap(), 1);
    let last = r.last_score(&turn.id).unwrap().expect("应有打分记录");
    assert_eq!(last.total, 60);
    assert_eq!(last.verdict, Verdict::NeedsCorrection);
    assert_eq!(last.dimensions.len(), 1);
    assert_eq!(last.model_id, "qwen2.5:7b");
}

#[test]
fn save_turn_state_rejects_unknown_turn() {
    let mut r = repo();
    let err = r
        .save_turn_state("trn_missing", PracticeState::Idle, 0)
        .unwrap_err();
    assert!(matches!(err, opensay_core::RepoError::NotFound(_)));
}

#[test]
fn last_score_returns_most_recent_attempt() {
    let mut r = repo();
    let s = r.create_session("t", "1.0.0", 1).unwrap();
    let t = r.create_turn(&s.id, 1, "p", 2).unwrap();
    r.append_score(&make_score(&t.id, 1, 55, 10)).unwrap();
    r.append_score(&make_score(&t.id, 2, 91, 20)).unwrap();

    let last = r.last_score(&t.id).unwrap().unwrap();
    assert_eq!(last.attempt, 2);
    assert_eq!(last.total, 91);
    assert_eq!(last.verdict, Verdict::Confirmed);
    assert_eq!(r.score_count(&t.id).unwrap(), 2);
}

#[test]
fn low_score_turns_feeds_mistake_book() {
    let mut r = repo();
    let s = r.create_session("topic", "1.0.0", 1).unwrap();
    let t1 = r.create_turn(&s.id, 1, "p1", 10).unwrap();
    let t2 = r.create_turn(&s.id, 2, "p2", 20).unwrap();
    let t3 = r.create_turn(&s.id, 3, "p3", 30).unwrap();

    r.append_score(&make_score(&t1.id, 1, 60, 11)).unwrap();
    r.append_score(&make_score(&t2.id, 1, 95, 21)).unwrap();
    r.append_score(&make_score(&t3.id, 1, 70, 31)).unwrap();

    let low = r.low_score_turns(85, 10).unwrap();
    assert_eq!(low.len(), 2, "低于 85 的应有两轮");
    // 按最近打分倒序：t3(31) 在前，t1(11) 在后
    assert_eq!(low[0].id, t3.id);
    assert_eq!(low[1].id, t1.id);
}

#[test]
fn restore_machine_from_store() {
    let mut r = repo();
    let s = r.create_session("Describe your hometown", "1.0.0", 1_000).unwrap();
    let t = r.create_turn(&s.id, 1, "Part 1", 1_001).unwrap();

    // 用户提交了一次，未达标，进入修改态
    r.save_turn_state(&t.id, PracticeState::NeedsCorrection, 1).unwrap();
    r.append_score(&make_score(&t.id, 1, 60, 1_002)).unwrap();

    // 模拟重启：从库里读回
    let latest: TurnRecord = r.latest_turn(&s.id).unwrap().unwrap();
    let last = r.last_score(&t.id).unwrap().unwrap();
    assert_eq!(latest.state, PracticeState::NeedsCorrection);
    assert_eq!(latest.attempts, 1);

    let report = ScoreReport {
        dimensions: last.dimensions.clone(),
        total: last.total,
        comments: vec![],
    };
    let mut machine =
        PracticeMachine::restore(Thresholds::default(), latest.state, latest.attempts, Some(report));

    assert_eq!(machine.state(), PracticeState::NeedsCorrection);
    assert_eq!(machine.attempts(), 1);

    // 恢复后还能继续这一轮
    machine.submit_answer().unwrap();
    assert_eq!(machine.state(), PracticeState::AwaitingScore);
    assert_eq!(machine.attempts(), 2);
}

#[test]
fn list_sessions_is_recent_first() {
    let mut r = repo();
    r.create_session("old", "1.0.0", 100).unwrap();
    r.create_session("new", "1.0.0", 300).unwrap();
    r.create_session("mid", "1.0.0", 200).unwrap();

    let sessions = r.list_sessions(10).unwrap();
    assert_eq!(sessions.len(), 3);
    assert_eq!(sessions[0].topic, "new");
    assert_eq!(sessions[2].topic, "old");
}
