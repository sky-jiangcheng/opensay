//! 练习状态的唯一所有者。
//!
//! 为什么用 Actor 而不是 `Mutex<PracticeMachine>`：
//! - 状态转移顺序由消息队列天然串行化，不依赖锁的公平性；
//! - 模型调用这类长 IO **不进入** Actor（在调用方完成后再投递 `ApplyScore`），
//!   因此不会出现「拿着锁等网络」的情况；
//! - 仓储与状态机在同一个所有者里，不可能出现两者不一致。

use opensay_core::{
    CoachError, MachineSnapshot, MessageRecord, PracticeMachine, ScoreRecord, ScoreReport, Session,
    SessionRepo, Thresholds, TurnRecord,
};
use tokio::sync::{mpsc, oneshot};

pub type Reply<T> = oneshot::Sender<Result<T, CoachError>>;

/// 落库所需、但领域层不该知道的上下文。
#[derive(Debug, Clone)]
pub struct PersistMeta {
    pub topic: String,
    pub answer: String,
    pub model_id: String,
    pub config_version: String,
}

#[derive(Debug, Clone, Default)]
pub struct CurrentContext {
    pub session_id: Option<String>,
    pub turn_id: Option<String>,
    pub ordinal: u32,
}

pub enum CoachCommand {
    Submit {
        reply: Reply<MachineSnapshot>,
    },
    ApplyScore {
        report: ScoreReport,
        meta: PersistMeta,
        reply: Reply<MachineSnapshot>,
    },
    NextTurn {
        reply: Reply<MachineSnapshot>,
    },
    Reset {
        reply: Reply<MachineSnapshot>,
    },
    Snapshot {
        reply: Reply<MachineSnapshot>,
    },
    StartSession {
        topic: String,
        config_version: String,
        reply: Reply<Session>,
    },
    Restore {
        session_id: String,
        reply: Reply<MachineSnapshot>,
    },
    ListSessions {
        limit: usize,
        reply: Reply<Vec<Session>>,
    },
    LowScoreTurns {
        below: u8,
        limit: usize,
        reply: Reply<Vec<TurnRecord>>,
    },
    SetThresholds {
        thresholds: Thresholds,
        reply: Reply<()>,
    },
}

pub struct CoachActor {
    machine: PracticeMachine,
    repo: Box<dyn SessionRepo + Send>,
    current: CurrentContext,
    thresholds: Thresholds,
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl CoachActor {
    pub fn new(repo: Box<dyn SessionRepo + Send>, thresholds: Thresholds) -> Self {
        CoachActor {
            machine: PracticeMachine::new(thresholds),
            repo,
            current: CurrentContext::default(),
            thresholds,
        }
    }

    pub async fn run(mut self, mut rx: mpsc::Receiver<CoachCommand>) {
        while let Some(cmd) = rx.recv().await {
            self.handle(cmd);
        }
    }

    fn handle(&mut self, cmd: CoachCommand) {
        match cmd {
            CoachCommand::Submit { reply } => {
                let _ = reply.send(self.submit());
            }
            CoachCommand::ApplyScore {
                report,
                meta,
                reply,
            } => {
                let _ = reply.send(self.apply_score(report, meta));
            }
            CoachCommand::NextTurn { reply } => {
                let _ = reply.send(self.next_turn());
            }
            CoachCommand::Reset { reply } => {
                let _ = reply.send(Ok(self.reset()));
            }
            CoachCommand::Snapshot { reply } => {
                let _ = reply.send(Ok(self.machine.snapshot()));
            }
            CoachCommand::StartSession {
                topic,
                config_version,
                reply,
            } => {
                let _ = reply.send(self.start_session(&topic, &config_version));
            }
            CoachCommand::Restore {
                session_id,
                reply,
            } => {
                let _ = reply.send(self.restore(&session_id));
            }
            CoachCommand::ListSessions { limit, reply } => {
                let _ = reply.send(self.repo.list_sessions(limit).map_err(CoachError::from));
            }
            CoachCommand::LowScoreTurns {
                below,
                limit,
                reply,
            } => {
                let _ = reply.send(
                    self.repo
                        .low_score_turns(below, limit)
                        .map_err(CoachError::from),
                );
            }
            CoachCommand::SetThresholds {
                thresholds,
                reply,
            } => {
                self.thresholds = thresholds;
                // 状态机内部也持有阈值，必须同步，否则判定会用旧值。
                self.machine.set_thresholds(thresholds);
                let _ = reply.send(Ok(()));
            }
        }
    }

    fn submit(&mut self) -> Result<MachineSnapshot, CoachError> {
        self.machine.submit_answer()?;
        Ok(self.machine.snapshot())
    }

    fn next_turn(&mut self) -> Result<MachineSnapshot, CoachError> {
        self.machine.next_turn()?;
        self.current.turn_id = None;
        Ok(self.machine.snapshot())
    }

    fn reset(&mut self) -> MachineSnapshot {
        self.machine.reset();
        self.current.turn_id = None;
        self.current.ordinal = 0;
        self.machine.snapshot()
    }

    fn apply_score(
        &mut self,
        report: ScoreReport,
        meta: PersistMeta,
    ) -> Result<MachineSnapshot, CoachError> {
        // 先记下转移前的上下文；落库失败时需要把它和状态机一起回滚，
        // 避免「状态机已前进、库里没记录」的不一致。
        let context_before = self.current.clone();
        self.machine.apply_score(report.clone())?;

        match self.persist(&report, &meta) {
            Ok(()) => Ok(self.machine.snapshot()),
            Err(e) => {
                // 回滚：撤销这次 apply_score 的状态转移，并恢复转移前的上下文。
                self.machine.undo_last_apply_score();
                self.current = context_before;
                tracing::warn!(error = %e, "打分落库失败，已回滚状态机与上下文");
                Err(e)
            }
        }
    }

    fn persist(
        &mut self,
        report: &ScoreReport,
        meta: &PersistMeta,
    ) -> Result<(), CoachError> {
        let now = now_millis();

        let session_id = match &self.current.session_id {
            Some(id) => id.clone(),
            None => {
                let session = self
                    .repo
                    .create_session(&meta.topic, &meta.config_version, now)?;
                self.current.session_id = Some(session.id.clone());
                session.id
            }
        };

        let turn_id = match &self.current.turn_id {
            Some(id) => id.clone(),
            None => {
                let ordinal = self.current.ordinal + 1;
                let turn = self
                    .repo
                    .create_turn(&session_id, ordinal, &meta.topic, now)?;
                self.current.turn_id = Some(turn.id.clone());
                self.current.ordinal = ordinal;
                turn.id
            }
        };

        // 消息与打分共用同一序号（本轮第几次提交），由状态机快照决定。
        let attempt = self.machine.attempts();

        self.repo.append_message(&MessageRecord {
            id: format!("msg_{turn_id}_{attempt}"),
            turn_id: turn_id.clone(),
            role: "user".to_string(),
            content: meta.answer.clone(),
            created_at: now,
        })?;

        self.repo.append_score(&ScoreRecord {
            id: format!("scr_{turn_id}_{attempt}"),
            turn_id: turn_id.clone(),
            attempt,
            total: report.total,
            verdict: report.verdict(&self.thresholds),
            dimensions: report.dimensions.clone(),
            model_id: meta.model_id.clone(),
            created_at: now,
        })?;

        self.repo.save_turn_state(&turn_id, self.machine.state(), attempt)?;

        tracing::debug!(
            turn_id = %turn_id,
            attempt,
            total = report.total,
            "评分已落库"
        );

        Ok(())
    }

    fn start_session(
        &mut self,
        topic: &str,
        config_version: &str,
    ) -> Result<Session, CoachError> {
        let session = self
            .repo
            .create_session(topic, config_version, now_millis())?;
        self.machine = PracticeMachine::new(self.thresholds);
        self.current = CurrentContext {
            session_id: Some(session.id.clone()),
            turn_id: None,
            ordinal: 0,
        };
        Ok(session)
    }

    fn restore(&mut self, session_id: &str) -> Result<MachineSnapshot, CoachError> {
        let turn = self.repo.latest_turn(session_id)?;
        let last = match &turn {
            Some(t) => self.repo.last_score(&t.id)?,
            None => None,
        };

        self.machine = match &turn {
            Some(t) => {
                let report = last.map(|s| ScoreReport {
                    dimensions: s.dimensions,
                    total: s.total,
                    comments: vec![],
                });
                PracticeMachine::restore(self.thresholds, t.state, t.attempts, report)
            }
            None => PracticeMachine::new(self.thresholds),
        };

        self.current = CurrentContext {
            session_id: Some(session_id.to_string()),
            turn_id: turn.as_ref().map(|t| t.id.clone()),
            ordinal: turn.as_ref().map(|t| t.ordinal).unwrap_or(0),
        };

        Ok(self.machine.snapshot())
    }
}

/// Actor 的远程句柄：发送命令并等待结果。
#[derive(Clone)]
pub struct CoachHandle {
    tx: mpsc::Sender<CoachCommand>,
}

impl CoachHandle {
    /// 启动 Actor。
    ///
    /// 优先复用当前 tokio runtime；若不在 runtime 上下文里（例如应用启动早期），
    /// 就开一个专用线程跑 runtime，避免 `tokio::spawn` panic。
    pub fn spawn(repo: Box<dyn SessionRepo + Send>, thresholds: Thresholds) -> Self {
        let (tx, rx) = mpsc::channel(64);
        let actor = CoachActor::new(repo, thresholds);

        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(actor.run(rx));
            }
            Err(_) => {
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .build()
                        .expect("创建 tokio runtime 失败");
                    rt.block_on(actor.run(rx));
                });
            }
        }

        CoachHandle { tx }
    }

    async fn call<T>(&self, make: impl FnOnce(Reply<T>) -> CoachCommand) -> Result<T, CoachError> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .send(make(tx))
            .await
            .map_err(|_| CoachError::Internal("练习服务已停止".to_string()))?;
        rx.await
            .map_err(|_| CoachError::Internal("练习服务无响应".to_string()))?
    }

    pub async fn submit(&self) -> Result<MachineSnapshot, CoachError> {
        self.call(|reply| CoachCommand::Submit { reply }).await
    }

    pub async fn apply_score(
        &self,
        report: ScoreReport,
        meta: PersistMeta,
    ) -> Result<MachineSnapshot, CoachError> {
        self.call(|reply| CoachCommand::ApplyScore {
            report,
            meta,
            reply,
        })
        .await
    }

    pub async fn next_turn(&self) -> Result<MachineSnapshot, CoachError> {
        self.call(|reply| CoachCommand::NextTurn { reply }).await
    }

    pub async fn reset(&self) -> Result<MachineSnapshot, CoachError> {
        self.call(|reply| CoachCommand::Reset { reply }).await
    }

    pub async fn snapshot(&self) -> Result<MachineSnapshot, CoachError> {
        self.call(|reply| CoachCommand::Snapshot { reply }).await
    }

    pub async fn start_session(
        &self,
        topic: String,
        config_version: String,
    ) -> Result<Session, CoachError> {
        self.call(|reply| CoachCommand::StartSession {
            topic,
            config_version,
            reply,
        })
        .await
    }

    pub async fn restore(&self, session_id: String) -> Result<MachineSnapshot, CoachError> {
        self.call(|reply| CoachCommand::Restore { session_id, reply })
            .await
    }

    pub async fn list_sessions(&self, limit: usize) -> Result<Vec<Session>, CoachError> {
        self.call(|reply| CoachCommand::ListSessions { limit, reply })
            .await
    }

    pub async fn low_score_turns(
        &self,
        below: u8,
        limit: usize,
    ) -> Result<Vec<TurnRecord>, CoachError> {
        self.call(|reply| CoachCommand::LowScoreTurns { below, limit, reply })
            .await
    }

    pub async fn set_thresholds(&self, thresholds: Thresholds) -> Result<(), CoachError> {
        self.call(|reply| CoachCommand::SetThresholds { thresholds, reply })
            .await
    }
}
