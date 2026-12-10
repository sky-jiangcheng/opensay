//! SQLite 仓储的集成测试：覆盖落库、恢复、错题本。

use opensay_core::{
    DimensionScore, Language, PracticeMachine, PracticeState, ScoreRecord, ScoreReport,
    SessionFilter, SessionMode, SessionRepo, SessionSort, Thresholds, TurnRecord, UiLanguage,
    Verdict,
};
use opensay_store::SqliteRepo;

fn repo() -> SqliteRepo {
    SqliteRepo::open(":memory:").expect("内存库应能打开")
}

#[test]
fn legacy_database_gets_language_defaults() {
    let path =
        std::env::temp_dir().join(format!("opensay-lang-migration-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                topic TEXT NOT NULL,
                config_version TEXT NOT NULL,
                started_at INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                role TEXT,
                mode TEXT NOT NULL DEFAULT 'coach'
             );
             INSERT INTO sessions (id, topic, config_version, started_at)
             VALUES ('ses_old', 'old', '1.0.0', 1);",
        )
        .unwrap();
    }
    let repo = SqliteRepo::open(path.to_str().unwrap()).unwrap();
    let session = repo.get_session("ses_old").unwrap().unwrap();
    assert_eq!(session.target_language, Language::En);
    assert_eq!(session.ui_language, UiLanguage::ZhCn);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn session_language_is_stable_across_switches() {
    let mut r = repo();
    let ja = r
        .create_session(
            "japanese",
            "1.0.0",
            1,
            None,
            SessionMode::Coach,
            Language::Ja,
            UiLanguage::JaJp,
        )
        .unwrap();
    let en = r
        .create_session(
            "english",
            "1.0.0",
            2,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let back = r.get_session(&ja.id).unwrap().unwrap();
    assert_eq!(back.target_language, Language::Ja);
    assert_eq!(back.ui_language, UiLanguage::JaJp);
    assert_eq!(back.topic, "japanese");

    let back = r.get_session(&en.id).unwrap().unwrap();
    assert_eq!(back.target_language, Language::En);
    assert_eq!(back.ui_language, UiLanguage::ZhCn);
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
        upgrade: None,
        alternatives: vec![],
    }
}

#[test]
fn session_turn_and_score_roundtrip() {
    let mut r = repo();
    let session = r
        .create_session(
            "Describe your hometown",
            "1.0.0",
            1_000,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    assert!(session.id.starts_with("ses_"));

    let turn = r.create_turn(&session.id, 1, "Part 1", 1_001).unwrap();
    assert_eq!(turn.state, PracticeState::Idle);
    assert_eq!(turn.attempts, 0);

    r.save_turn_state(&turn.id, PracticeState::AwaitingScore, 1)
        .unwrap();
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
    let s = r
        .create_session(
            "t",
            "1.0.0",
            1,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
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
    let s = r
        .create_session(
            "topic",
            "1.0.0",
            1,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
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
fn low_score_turns_uses_latest_score_only() {
    let mut r = repo();
    let s = r
        .create_session(
            "topic",
            "1.0.0",
            1,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let improved = r.create_turn(&s.id, 1, "improved", 10).unwrap();
    let still_low = r.create_turn(&s.id, 2, "still-low", 20).unwrap();

    r.append_score(&make_score(&improved.id, 1, 60, 11))
        .unwrap();
    r.append_score(&make_score(&improved.id, 2, 90, 12))
        .unwrap();
    r.append_score(&make_score(&still_low.id, 1, 70, 21))
        .unwrap();

    let low = r.low_score_turns(85, 10).unwrap();
    assert_eq!(low.len(), 1, "最新评分达标后不再算错题");
    assert_eq!(low[0].id, still_low.id);
}

#[test]
fn restore_machine_from_store() {
    let mut r = repo();
    let s = r
        .create_session(
            "Describe your hometown",
            "1.0.0",
            1_000,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let t = r.create_turn(&s.id, 1, "Part 1", 1_001).unwrap();

    // 用户提交了一次，未达标，进入修改态
    r.save_turn_state(&t.id, PracticeState::NeedsCorrection, 1)
        .unwrap();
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
        ..Default::default()
    };
    let mut machine = PracticeMachine::restore(
        Thresholds::default(),
        latest.state,
        latest.attempts,
        Some(report),
    );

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
    r.create_session(
        "old",
        "1.0.0",
        100,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.create_session(
        "new",
        "1.0.0",
        300,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.create_session(
        "mid",
        "1.0.0",
        200,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();

    let sessions = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(sessions.len(), 3);
    assert_eq!(sessions[0].topic, "new");
    assert_eq!(sessions[2].topic, "old");
}

#[test]
fn list_sessions_carries_last_score() {
    let mut r = repo();
    let session = r
        .create_session(
            "Describe your weekend",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let turn = r.create_turn(&session.id, 1, "Part 1", 101).unwrap();

    // 还没打分：列表里不该有分数。
    let listed = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(listed[0].last_score, None);

    // 打了两次分：列表取最后一次。
    r.append_score(&make_score(&turn.id, 1, 60, 102)).unwrap();
    r.append_score(&make_score(&turn.id, 2, 91, 103)).unwrap();
    let listed = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(listed[0].last_score, Some(91));
    // 单条读取也要带得上。
    let found = r.get_session(&session.id).unwrap().expect("应能读到会话");
    assert_eq!(found.last_score, Some(91));
}

#[test]
fn get_session_returns_record_or_none() {
    let mut r = repo();
    let s = r
        .create_session(
            "topic",
            "1.0.0",
            10,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let found = r.get_session(&s.id).unwrap().expect("应能读到会话");
    assert_eq!(found, s);
    assert!(r.get_session("ses_missing").unwrap().is_none());
}

#[test]
fn search_sessions_is_case_insensitive_and_recent_first() {
    let mut r = repo();
    r.create_session(
        "Describe your hometown",
        "1.0.0",
        100,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.create_session(
        "describe your weekend",
        "1.0.0",
        300,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.create_session(
        "Talk about food",
        "1.0.0",
        200,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();

    let hits = r
        .search_sessions("DESCRIBE", 10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].topic, "describe your weekend", "最近开始的排前面");
    assert_eq!(hits[1].topic, "Describe your hometown");

    let limited = r
        .search_sessions("describe", 1, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].topic, "describe your weekend");
}

#[test]
fn search_escapes_like_wildcards() {
    let mut r = repo();
    r.create_session(
        "100% done",
        "1.0.0",
        100,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.create_session(
        "100X done",
        "1.0.0",
        200,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.create_session(
        "under_score",
        "1.0.0",
        300,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();

    let percent = r
        .search_sessions("%", 10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(percent.len(), 1);
    assert_eq!(percent[0].topic, "100% done");

    let underscore = r
        .search_sessions("_", 10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(underscore.len(), 1);
    assert_eq!(underscore[0].topic, "under_score");
}

#[test]
fn rename_session_updates_topic() {
    let mut r = repo();
    let s = r
        .create_session(
            "old topic",
            "1.0.0",
            10,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let renamed = r.rename_session(&s.id, "new topic").unwrap();
    assert_eq!(renamed.id, s.id);
    assert_eq!(renamed.topic, "new topic");

    let stored = r.get_session(&s.id).unwrap().unwrap();
    assert_eq!(stored.topic, "new topic");

    let hits = r
        .search_sessions("new", 10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, s.id);

    let err = r.rename_session("ses_missing", "x").unwrap_err();
    assert!(matches!(err, opensay_core::RepoError::NotFound(_)));
}

#[test]
fn delete_session_cascades_and_keeps_other_sessions() {
    let mut r = repo();
    let doomed = r
        .create_session(
            "doomed",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let kept = r
        .create_session(
            "kept",
            "1.0.0",
            200,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let d = r.create_turn(&doomed.id, 1, "p", 101).unwrap();
    r.append_score(&make_score(&d.id, 1, 60, 102)).unwrap();
    r.append_message(&opensay_core::MessageRecord {
        id: "msg_doomed".to_string(),
        turn_id: d.id.clone(),
        role: "user".to_string(),
        content: "hello".to_string(),
        created_at: 103,
    })
    .unwrap();

    let k = r.create_turn(&kept.id, 1, "p", 201).unwrap();
    r.append_score(&make_score(&k.id, 1, 95, 202)).unwrap();

    r.delete_session(&doomed.id).unwrap();

    assert!(r.get_session(&doomed.id).unwrap().is_none());
    assert!(r.list_turns(&doomed.id).unwrap().is_empty());
    assert!(r.list_messages(&doomed.id).unwrap().is_empty());
    assert!(r.list_scores(&doomed.id).unwrap().is_empty());

    // 其他会话不受影响。
    assert!(r.get_session(&kept.id).unwrap().is_some());
    assert_eq!(r.list_turns(&kept.id).unwrap().len(), 1);
    assert_eq!(r.list_scores(&kept.id).unwrap().len(), 1);

    let err = r.delete_session(&doomed.id).unwrap_err();
    assert!(matches!(err, opensay_core::RepoError::NotFound(_)));
}

#[test]
fn pinned_sessions_sort_first_across_modes() {
    let mut r = repo();
    let alpha = r
        .create_session(
            "alpha",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let beta = r
        .create_session(
            "beta",
            "1.0.0",
            200,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let gamma = r
        .create_session(
            "gamma",
            "1.0.0",
            300,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    r.set_session_pinned(&alpha.id, true).unwrap();

    let recent = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(recent[0].id, alpha.id, "置顶永远第一");
    assert!(recent[0].pinned);
    assert_eq!(recent[1].id, gamma.id);
    assert_eq!(recent[2].id, beta.id);

    let oldest = r
        .list_sessions(10, SessionSort::Oldest, SessionFilter::All)
        .unwrap();
    assert_eq!(oldest[0].id, alpha.id);
    assert_eq!(oldest[1].id, beta.id);
    assert_eq!(oldest[2].id, gamma.id);

    let topic = r
        .list_sessions(10, SessionSort::Topic, SessionFilter::All)
        .unwrap();
    assert_eq!(topic[0].id, alpha.id);
    assert_eq!(topic[1].id, beta.id);
    assert_eq!(topic[2].id, gamma.id);

    // 搜索同样遵守置顶与排序。
    let hits = r
        .search_sessions("a", 10, SessionSort::Oldest, SessionFilter::All)
        .unwrap();
    assert_eq!(hits[0].id, alpha.id);
}

#[test]
fn set_session_pinned_toggles_and_persists() {
    let mut r = repo();
    let s = r
        .create_session(
            "topic",
            "1.0.0",
            1,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    assert!(!s.pinned);

    let pinned = r.set_session_pinned(&s.id, true).unwrap();
    assert!(pinned.pinned);
    assert!(r.get_session(&s.id).unwrap().unwrap().pinned);

    let unpinned = r.set_session_pinned(&s.id, false).unwrap();
    assert!(!unpinned.pinned);

    let err = r.set_session_pinned("ses_missing", true).unwrap_err();
    assert!(matches!(err, opensay_core::RepoError::NotFound(_)));
}

#[test]
fn filter_pinned_and_recent_window() {
    let mut r = repo();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let recent = r
        .create_session(
            "recent topic",
            "1.0.0",
            now,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let old = r
        .create_session(
            "old topic",
            "1.0.0",
            now - 30 * 86_400_000,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    r.set_session_pinned(&old.id, true).unwrap();

    let pinned = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::Pinned)
        .unwrap();
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].id, old.id);

    let since = r
        .list_sessions(
            10,
            SessionSort::Recent,
            SessionFilter::Since(now - 7 * 86_400_000),
        )
        .unwrap();
    assert_eq!(since.len(), 1);
    assert_eq!(since[0].id, recent.id);

    // 关键词 + 筛选组合：已置顶的老会话不在最近窗口内。
    let combined = r
        .search_sessions(
            "topic",
            10,
            SessionSort::Recent,
            SessionFilter::Since(now - 7 * 86_400_000),
        )
        .unwrap();
    assert_eq!(combined.len(), 1);
    assert_eq!(combined[0].id, recent.id);
}

#[test]
fn filter_low_score_sessions() {
    let mut r = repo();
    let good = r
        .create_session(
            "good session",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let low = r
        .create_session(
            "low session",
            "1.0.0",
            200,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let gt = r.create_turn(&good.id, 1, "p", 101).unwrap();
    r.append_score(&make_score(&gt.id, 1, 95, 102)).unwrap();
    let lt = r.create_turn(&low.id, 1, "p", 201).unwrap();
    r.append_score(&make_score(&lt.id, 1, 60, 202)).unwrap();

    let flagged = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::LowScore(85))
        .unwrap();
    assert_eq!(flagged.len(), 1);
    assert_eq!(flagged[0].id, low.id);

    // 阈值调高后两边都算低分。
    let flagged = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::LowScore(99))
        .unwrap();
    assert_eq!(flagged.len(), 2);

    // 搜索 + 低分筛选组合。
    let searched = r
        .search_sessions("low", 10, SessionSort::Recent, SessionFilter::LowScore(85))
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, low.id);
}

#[test]
fn legacy_database_gets_pinned_column_on_open() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("opensay-legacy-{nanos}.db"));
    let path_str = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);

    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
               id TEXT PRIMARY KEY, topic TEXT NOT NULL,
               config_version TEXT NOT NULL, started_at INTEGER NOT NULL
             );
             INSERT INTO sessions (id, topic, config_version, started_at)
             VALUES ('ses_legacy', 'legacy topic', '1.0.0', 1);",
        )
        .unwrap();
    }

    let r = SqliteRepo::open(&path_str).unwrap();
    let legacy = r.get_session("ses_legacy").unwrap().unwrap();
    assert_eq!(legacy.topic, "legacy topic");
    assert!(!legacy.pinned, "老记录默认不置顶");

    drop(r);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn multiple_pinned_sessions_stay_above_unpinned() {
    let mut r = repo();
    let a = r
        .create_session(
            "a",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let b = r
        .create_session(
            "b",
            "1.0.0",
            200,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let c = r
        .create_session(
            "c",
            "1.0.0",
            300,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    r.set_session_pinned(&a.id, true).unwrap();
    r.set_session_pinned(&c.id, true).unwrap();

    // 最近优先：置顶组内部也按时间倒序，未置顶排在后面。
    let recent = r
        .list_sessions(10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert_eq!(recent[0].id, c.id);
    assert_eq!(recent[1].id, a.id);
    assert_eq!(recent[2].id, b.id);
    assert!(recent[0].pinned && recent[1].pinned && !recent[2].pinned);

    // 最早优先：置顶仍在前，组内按时间正序。
    let oldest = r
        .list_sessions(10, SessionSort::Oldest, SessionFilter::All)
        .unwrap();
    assert_eq!(oldest[0].id, a.id);
    assert_eq!(oldest[1].id, c.id);
    assert_eq!(oldest[2].id, b.id);
}

#[test]
fn pinned_state_survives_reopen() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("opensay-pin-{nanos}.db"));
    let path_str = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);

    let session_id;
    {
        let mut r = SqliteRepo::open(&path_str).unwrap();
        let s = r
            .create_session(
                "persisted pin",
                "1.0.0",
                100,
                None,
                SessionMode::Coach,
                Language::En,
                UiLanguage::ZhCn,
            )
            .unwrap();
        r.set_session_pinned(&s.id, true).unwrap();
        session_id = s.id;
    }

    // 模拟重启：重新打开同一个文件库。
    {
        let r = SqliteRepo::open(&path_str).unwrap();
        let s = r.get_session(&session_id).unwrap().unwrap();
        assert!(s.pinned, "置顶状态应落盘");

        let filtered = r
            .list_sessions(10, SessionSort::Recent, SessionFilter::Pinned)
            .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, session_id);
    }

    let _ = std::fs::remove_file(&path);
}

#[test]
fn search_combines_with_pinned_filter() {
    let mut r = repo();
    let pinned = r
        .create_session(
            "Alpha pinned",
            "1.0.0",
            300,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let plain = r
        .create_session(
            "Alpha plain",
            "1.0.0",
            200,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    r.create_session(
        "Beta other",
        "1.0.0",
        100,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();
    r.set_session_pinned(&pinned.id, true).unwrap();

    let hits = r
        .search_sessions("alpha", 10, SessionSort::Recent, SessionFilter::Pinned)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, pinned.id);
    assert!(hits.iter().all(|s| s.id != plain.id));

    let none = r
        .search_sessions("missing", 10, SessionSort::Recent, SessionFilter::All)
        .unwrap();
    assert!(none.is_empty());
}

#[test]
fn recent_filter_includes_exact_boundary() {
    let mut r = repo();
    let boundary = r
        .create_session(
            "boundary",
            "1.0.0",
            1_000,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    r.create_session(
        "before",
        "1.0.0",
        999,
        None,
        SessionMode::Coach,
        Language::En,
        UiLanguage::ZhCn,
    )
    .unwrap();

    // `Since` 是闭区间：时间戳恰好等于边界也要包含。
    let hits = r
        .list_sessions(10, SessionSort::Oldest, SessionFilter::Since(1_000))
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, boundary.id);
}

#[test]
fn filter_sort_and_limit_combine() {
    let mut r = repo();
    let s1 = r
        .create_session(
            "low one",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let s2 = r
        .create_session(
            "low two",
            "1.0.0",
            200,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let s3 = r
        .create_session(
            "low three",
            "1.0.0",
            300,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let good = r
        .create_session(
            "good",
            "1.0.0",
            400,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let t1 = r.create_turn(&s1.id, 1, "p", 101).unwrap();
    r.append_score(&make_score(&t1.id, 1, 60, 102)).unwrap();
    let t2 = r.create_turn(&s2.id, 1, "p", 201).unwrap();
    r.append_score(&make_score(&t2.id, 1, 70, 202)).unwrap();
    let t3 = r.create_turn(&s3.id, 1, "p", 301).unwrap();
    r.append_score(&make_score(&t3.id, 1, 80, 302)).unwrap();
    let tg = r.create_turn(&good.id, 1, "p", 401).unwrap();
    r.append_score(&make_score(&tg.id, 1, 95, 402)).unwrap();

    // 低分 + 最早 + limit 2：只取时间最早的 s1、s2。
    let hits = r
        .list_sessions(2, SessionSort::Oldest, SessionFilter::LowScore(85))
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, s1.id);
    assert_eq!(hits[1].id, s2.id);
    assert!(hits.iter().all(|s| s.id != good.id));
}

/// 陪练、助力与翻译是三段独立的对话：按模式筛选要把它们分开。
#[test]
fn sessions_can_be_filtered_by_mode() {
    let mut r = repo();
    let coach = r
        .create_session(
            "coach one",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let free = r
        .create_session(
            "free one",
            "1.0.0",
            200,
            None,
            SessionMode::Boost,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let coach_two = r
        .create_session(
            "coach two",
            "1.0.0",
            300,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();

    let coaches = r
        .list_sessions(
            10,
            SessionSort::Recent,
            SessionFilter::Mode(SessionMode::Coach),
        )
        .unwrap();
    assert_eq!(coaches.len(), 2);
    assert!(coaches.iter().all(|s| s.mode == SessionMode::Coach));

    let frees = r
        .list_sessions(
            10,
            SessionSort::Recent,
            SessionFilter::Mode(SessionMode::Boost),
        )
        .unwrap();
    assert_eq!(frees.len(), 1);
    assert_eq!(frees[0].id, free.id);

    // 读回来时模式也要在：旧库迁移过的记录默认算陪练。
    assert_eq!(
        r.get_session(&coach.id).unwrap().unwrap().mode,
        SessionMode::Coach
    );
    assert_eq!(
        r.get_session(&free.id).unwrap().unwrap().mode,
        SessionMode::Boost
    );
    assert_eq!(
        r.get_session(&coach_two.id).unwrap().unwrap().mode,
        SessionMode::Coach
    );
}

/// 「升级表达」要跟着打分一起落库：回头看旧记录也能照抄。
#[test]
fn upgrade_survives_a_round_trip() {
    let mut r = repo();
    let session = r
        .create_session(
            "topic",
            "1.0.0",
            100,
            None,
            SessionMode::Coach,
            Language::En,
            UiLanguage::ZhCn,
        )
        .unwrap();
    let turn = r.create_turn(&session.id, 1, "p", 101).unwrap();

    let mut score = make_score(&turn.id, 1, 78, 102);
    score.upgrade = Some("I'd rather go hiking than stay at home.".to_string());
    score.alternatives = vec!["On rainy weekends I prefer cooking at home.".to_string()];
    r.append_score(&score).unwrap();

    let scores = r.list_scores(&session.id).unwrap();
    assert_eq!(scores.len(), 1);
    assert_eq!(
        scores[0].upgrade.as_deref(),
        Some("I'd rather go hiking than stay at home.")
    );
    assert_eq!(scores[0].alternatives.len(), 1);
}
