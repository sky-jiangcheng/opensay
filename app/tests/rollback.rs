//! apply_score 的一致性回归：状态机推进后若落库失败，必须回滚，
//! 保证「状态机与数据库一致」，且这一轮仍可重新打分推进。

use opensay_app::CoachHandle;
use opensay_core::{
    DimensionScore, Language, PersistedTurn, PracticeState, RepoError, RoleId, ScoreRecord,
    ScoreReport, Session, SessionFilter, SessionRepo, SessionSort, Thresholds, TurnRecord,
    TurnWrite, UiLanguage,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 一个可注入失败的仓储：`fail` 为真时 `save_turn_state` 报错，模拟落库异常。
struct FailingRepo {
    fail: Arc<AtomicBool>,
}

impl SessionRepo for FailingRepo {
    #[allow(clippy::too_many_arguments)]
    fn create_session(
        &mut self,
        topic: &str,
        config_version: &str,
        at: i64,
        role: Option<RoleId>,
        mode: opensay_core::SessionMode,
        target_language: Language,
        ui_language: UiLanguage,
    ) -> Result<Session, RepoError> {
        Ok(Session {
            id: "ses_test".to_string(),
            topic: topic.to_string(),
            config_version: config_version.to_string(),
            started_at: at,
            pinned: false,
            role,
            mode,
            target_language,
            ui_language,
            last_score: None,
        })
    }

    fn set_session_role(
        &mut self,
        _session_id: &str,
        _role: Option<RoleId>,
    ) -> Result<(), RepoError> {
        Ok(())
    }

    fn create_turn(
        &mut self,
        session_id: &str,
        ordinal: u32,
        prompt: &str,
        at: i64,
    ) -> Result<TurnRecord, RepoError> {
        Ok(TurnRecord {
            id: "trn_test".to_string(),
            session_id: session_id.to_string(),
            ordinal,
            prompt: prompt.to_string(),
            state: PracticeState::Idle,
            attempts: 0,
            created_at: at,
        })
    }

    fn save_turn_state(
        &mut self,
        _turn_id: &str,
        _state: PracticeState,
        _attempts: u32,
    ) -> Result<(), RepoError> {
        if self.fail.load(Ordering::SeqCst) {
            Err(RepoError::Backend("injected persist failure".to_string()))
        } else {
            Ok(())
        }
    }

    fn append_score(&mut self, _score: &ScoreRecord) -> Result<(), RepoError> {
        Ok(())
    }

    fn append_message(&mut self, _message: &opensay_core::MessageRecord) -> Result<(), RepoError> {
        Ok(())
    }

    /// 一轮落库：故障注入点。真实实现是一个事务，这里只模拟成功/失败两种结局。
    fn persist_turn(&mut self, _write: TurnWrite<'_>) -> Result<PersistedTurn, RepoError> {
        if self.fail.load(Ordering::SeqCst) {
            Err(RepoError::Backend("injected persist failure".to_string()))
        } else {
            Ok(PersistedTurn {
                session_id: "ses_test".to_string(),
                turn_id: "trn_test".to_string(),
                ordinal: 1,
            })
        }
    }

    fn latest_turn(&self, _session_id: &str) -> Result<Option<TurnRecord>, RepoError> {
        Ok(None)
    }

    fn list_turns(&self, _session_id: &str) -> Result<Vec<TurnRecord>, RepoError> {
        Ok(vec![])
    }

    fn list_messages(
        &self,
        _session_id: &str,
    ) -> Result<Vec<opensay_core::MessageRecord>, RepoError> {
        Ok(vec![])
    }

    fn list_scores(&self, _session_id: &str) -> Result<Vec<ScoreRecord>, RepoError> {
        Ok(vec![])
    }

    fn last_score(&self, _turn_id: &str) -> Result<Option<ScoreRecord>, RepoError> {
        Ok(None)
    }

    fn score_count(&self, _turn_id: &str) -> Result<u32, RepoError> {
        Ok(0)
    }

    fn low_score_turns(&self, _below: u8, _limit: usize) -> Result<Vec<TurnRecord>, RepoError> {
        Ok(vec![])
    }

    fn list_sessions(
        &self,
        _limit: usize,
        _sort: SessionSort,
        _filter: SessionFilter,
    ) -> Result<Vec<Session>, RepoError> {
        Ok(vec![])
    }

    fn get_session(&self, _session_id: &str) -> Result<Option<Session>, RepoError> {
        Ok(None)
    }

    fn search_sessions(
        &self,
        _query: &str,
        _limit: usize,
        _sort: SessionSort,
        _filter: SessionFilter,
    ) -> Result<Vec<Session>, RepoError> {
        Ok(vec![])
    }

    fn rename_session(&mut self, session_id: &str, topic: &str) -> Result<Session, RepoError> {
        Ok(Session {
            id: session_id.to_string(),
            topic: topic.to_string(),
            config_version: "1.0.0".to_string(),
            started_at: 0,
            pinned: false,
            role: None,
            mode: opensay_core::SessionMode::Coach,
            target_language: Language::En,
            ui_language: UiLanguage::ZhCn,
            last_score: None,
        })
    }

    fn set_session_pinned(&mut self, session_id: &str, pinned: bool) -> Result<Session, RepoError> {
        Ok(Session {
            id: session_id.to_string(),
            topic: String::new(),
            config_version: "1.0.0".to_string(),
            started_at: 0,
            pinned,
            role: None,
            mode: opensay_core::SessionMode::Coach,
            target_language: Language::En,
            ui_language: UiLanguage::ZhCn,
            last_score: None,
        })
    }

    fn delete_session(&mut self, _session_id: &str) -> Result<(), RepoError> {
        Ok(())
    }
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

fn meta() -> opensay_app::PersistMeta {
    opensay_app::PersistMeta {
        topic: "Describe your hometown".to_string(),
        answer: "My hometown is a small city.".to_string(),
        model_id: "qwen2.5:7b".to_string(),
        config_version: "1.0.0".to_string(),
        role: None,
        mode: opensay_core::SessionMode::Coach,
        target_language: Language::En,
        ui_language: UiLanguage::ZhCn,
    }
}

#[tokio::test]
async fn apply_score_rolls_back_when_persist_fails() {
    let fail = Arc::new(AtomicBool::new(true));
    let coach = CoachHandle::spawn(
        Box::new(FailingRepo { fail: fail.clone() }),
        Thresholds::default(),
    );

    coach.submit().await.unwrap();
    let snap = coach.snapshot().await.unwrap();
    assert_eq!(snap.state, PracticeState::AwaitingScore);

    // 落库失败：错误必须向上返回，状态机回滚到打分前（仍是 AwaitingScore，attempts 不变）。
    let err = coach
        .apply_score(report(60), meta())
        .await
        .expect_err("落库失败应向上返回错误");
    assert!(
        err.to_string().contains("injected persist failure"),
        "实际错误: {err}"
    );

    let snap = coach.snapshot().await.unwrap();
    assert_eq!(
        snap.state,
        PracticeState::AwaitingScore,
        "回滚后应停留在打分前状态，而非 NeedsCorrection"
    );
    assert_eq!(snap.attempts, 1, "回滚不应改动 attempts");

    // 回滚后同一轮可重新打分并正常推进。
    fail.store(false, Ordering::SeqCst);
    let snap = coach
        .apply_score(report(95), meta())
        .await
        .expect("故障排除后应能推进");
    assert_eq!(snap.state, PracticeState::TurnComplete);
}
