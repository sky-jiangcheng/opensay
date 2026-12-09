//! SQLite 实现。
//!
//! 设计约束（见 `docs/ARCHITECTURE.md`）：
//! - 一次打分 = 一条不可变记录，只追加不覆盖；
//! - 状态机的 `state` / `attempts` 落在 `turns` 上，重启后据此恢复；
//! - 时间戳统一用 Unix 毫秒，避免时区问题。

use opensay_core::{
    Language, MessageRecord, PersistedTurn, PracticeState, RepoError, RoleId, ScoreRecord, Session,
    SessionFilter, SessionMode, SessionRepo, SessionSort, TurnRecord, TurnWrite, UiLanguage, Verdict,
};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS sessions (
  id             TEXT PRIMARY KEY,
  topic          TEXT NOT NULL,
  config_version TEXT NOT NULL,
  started_at     INTEGER NOT NULL,
  pinned         INTEGER NOT NULL DEFAULT 0,
  role            TEXT,
  mode            TEXT NOT NULL DEFAULT 'coach',
  target_language TEXT NOT NULL DEFAULT 'en',
  ui_language     TEXT NOT NULL DEFAULT 'zh-CN'
);

CREATE TABLE IF NOT EXISTS turns (
  id         TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  ordinal    INTEGER NOT NULL,
  prompt     TEXT NOT NULL DEFAULT '',
  state      TEXT NOT NULL,
  attempts   INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS messages (
  id         TEXT PRIMARY KEY,
  turn_id    TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  role       TEXT NOT NULL,
  content    TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS scores (
  id                TEXT PRIMARY KEY,
  turn_id           TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  attempt           INTEGER NOT NULL,
  total             INTEGER NOT NULL,
  verdict           TEXT NOT NULL,
  dimensions_json   TEXT NOT NULL,
  model_id          TEXT NOT NULL,
  created_at        INTEGER NOT NULL,
  upgrade           TEXT,
  alternatives_json TEXT NOT NULL DEFAULT '[]'
);

CREATE INDEX IF NOT EXISTS idx_turns_session ON turns(session_id);
CREATE INDEX IF NOT EXISTS idx_scores_turn   ON scores(turn_id);
CREATE INDEX IF NOT EXISTS idx_scores_total  ON scores(total);
"#;

pub struct SqliteRepo {
    conn: Connection,
}

impl SqliteRepo {
    /// 打开数据库。传 `:memory:` 得到内存库，适合测试。
    pub fn open(path: &str) -> Result<Self, RepoError> {
        let conn = if path == ":memory:" {
            Connection::open_in_memory()
        } else {
            Connection::open(path)
        }
        .map_err(backend)?;

        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(backend)?;
        let repo = SqliteRepo { conn };
        repo.migrate()?;
        Ok(repo)
    }

    fn migrate(&self) -> Result<(), RepoError> {
        self.conn.execute_batch(SCHEMA).map_err(backend)?;
        self.ensure_pinned_column()?;
        self.ensure_role_column()?;
        self.ensure_mode_column()?;
        self.ensure_language_columns()?;
        self.ensure_upgrade_columns()
    }

    /// 老库没有「升级表达」这两列：补上，让旧记录也有地方存照抄句。
    fn ensure_upgrade_columns(&self) -> Result<(), RepoError> {
        for (column, ddl) in [
            ("upgrade", "ALTER TABLE scores ADD COLUMN upgrade TEXT"),
            (
                "alternatives_json",
                "ALTER TABLE scores ADD COLUMN alternatives_json TEXT NOT NULL DEFAULT '[]'",
            ),
        ] {
            let exists: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('scores') WHERE name = ?1",
                    [column],
                    |r| r.get(0),
                )
                .map_err(backend)?;
            if exists == 0 {
                self.conn.execute(ddl, []).map_err(backend)?;
            }
        }
        Ok(())
    }

    /// 老库没有 `mode` 列：补上，让「陪练 / 自由对话」分得开。
    /// 旧记录一律算陪练模式——历史上只有陪练这一种。
    fn ensure_mode_column(&self) -> Result<(), RepoError> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = 'mode'",
                [],
                |r| r.get(0),
            )
            .map_err(backend)?;
        if exists == 0 {
            self.conn
                .execute(
                    "ALTER TABLE sessions ADD COLUMN mode TEXT NOT NULL DEFAULT 'coach'",
                    [],
                )
                .map_err(backend)?;
        }
        Ok(())
    }

    /// Old databases have no language columns; existing sessions stay en + zh-CN.
    fn ensure_language_columns(&self) -> Result<(), RepoError> {
        for (column, ddl) in [
            (
                "target_language",
                "ALTER TABLE sessions ADD COLUMN target_language TEXT NOT NULL DEFAULT 'en'",
            ),
            (
                "ui_language",
                "ALTER TABLE sessions ADD COLUMN ui_language TEXT NOT NULL DEFAULT 'zh-CN'",
            ),
        ] {
            let exists: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = ?1",
                    [column],
                    |r| r.get(0),
                )
                .map_err(backend)?;
            if exists == 0 {
                self.conn.execute(ddl, []).map_err(backend)?;
            }
        }
        Ok(())
    }

    /// 老库没有 `pinned` 列，启动时补上，避免升级后列表查询失败。
    fn ensure_pinned_column(&self) -> Result<(), RepoError> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = 'pinned'",
                [],
                |r| r.get(0),
            )
            .map_err(backend)?;
        if exists == 0 {
            self.conn
                .execute(
                    "ALTER TABLE sessions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(backend)?;
        }
        Ok(())
    }

    /// 老库没有 `role` 列：补上，让「这段对话是跟谁说的」能被记下来。
    /// 旧记录留空，界面上按默认角色显示，不追溯猜测。
    fn ensure_role_column(&self) -> Result<(), RepoError> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = 'role'",
                [],
                |r| r.get(0),
            )
            .map_err(backend)?;
        if exists == 0 {
            self.conn
                .execute("ALTER TABLE sessions ADD COLUMN role TEXT", [])
                .map_err(backend)?;
        }
        Ok(())
    }
}

fn backend(e: rusqlite::Error) -> RepoError {
    RepoError::Backend(e.to_string())
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::new_v4().simple())
}

/// 转义 LIKE 通配符，让用户输入的 `%` / `_` 按字面量匹配。
fn escape_like(query: &str) -> String {
    query
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// 置顶永远是第一排序键，其余按用户选择。
fn order_clause(sort: SessionSort) -> &'static str {
    match sort {
        SessionSort::Recent => "pinned DESC, started_at DESC, rowid DESC",
        SessionSort::Oldest => "pinned DESC, started_at ASC, rowid ASC",
        SessionSort::Topic => "pinned DESC, topic COLLATE NOCASE ASC, started_at DESC, rowid DESC",
    }
}

/// 组装「关键词 + 筛选 + 排序」的会话查询，参数顺序与占位符一致。
fn build_session_query(
    query: Option<&str>,
    sort: SessionSort,
    filter: SessionFilter,
    limit: usize,
) -> (String, Vec<Value>) {
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(query) = query {
        clauses.push("topic LIKE ? ESCAPE '\\'");
        values.push(Value::Text(format!("%{}%", escape_like(query))));
    }
    match filter {
        SessionFilter::All => {}
        SessionFilter::Pinned => clauses.push("pinned = 1"),
        SessionFilter::LowScore(below) => {
            clauses.push(
                "EXISTS (SELECT 1 FROM turns t JOIN scores sc ON sc.turn_id = t.id \
                 WHERE t.session_id = sessions.id AND sc.total < ?)",
            );
            values.push(Value::Integer(below as i64));
        }
        SessionFilter::Since(at) => {
            clauses.push("started_at >= ?");
            values.push(Value::Integer(at));
        }
        SessionFilter::Mode(mode) => {
            clauses.push("mode = ?");
            values.push(Value::Text(mode.as_str().to_string()));
        }
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT id, topic, config_version, started_at, pinned, role, mode,
                target_language, ui_language, {last_score_sql}
         FROM sessions{where_sql}
         ORDER BY {order} LIMIT {limit}",
        last_score_sql = LAST_SCORE_SQL,
        order = order_clause(sort)
    );
    (sql, values)
}

/// 会话最后一次打分：按打分时间倒序取一条。
///
/// 用相关子查询而不是 join：join 会把一个会话的多轮打分摊平成多行，
/// 会话列表就会重复出现同一个话题。
const LAST_SCORE_SQL: &str = "(SELECT sc.total FROM turns t JOIN scores sc ON sc.turn_id = t.id \
                              WHERE t.session_id = sessions.id \
                              ORDER BY sc.created_at DESC, sc.attempt DESC LIMIT 1)";

fn session_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Session> {
    let target = r.get::<_, String>(7)?;
    let ui = r.get::<_, String>(8)?;
    Ok(Session {
        id: r.get(0)?,
        topic: r.get(1)?,
        config_version: r.get(2)?,
        started_at: r.get(3)?,
        pinned: r.get(4)?,
        role: r
            .get::<_, Option<String>>(5)?
            .as_deref()
            .and_then(RoleId::parse),
        mode: r
            .get::<_, Option<String>>(6)?
            .as_deref()
            .and_then(SessionMode::parse)
            .unwrap_or_default(),
        target_language: Language::parse(&target).ok_or_else(|| {
            rusqlite::Error::InvalidColumnType(
                7,
                "target_language".into(),
                rusqlite::types::Type::Text,
            )
        })?,
        ui_language: UiLanguage::parse(&ui).ok_or_else(|| {
            rusqlite::Error::InvalidColumnType(
                8,
                "ui_language".into(),
                rusqlite::types::Type::Text,
            )
        })?,
        last_score: r.get::<_, Option<i64>>(9)?.map(|v| v as u8),
    })
}

// ---------------------------------------------------------------------------
// 行映射
// ---------------------------------------------------------------------------

struct RawTurn {
    id: String,
    session_id: String,
    ordinal: u32,
    prompt: String,
    state: String,
    attempts: u32,
    created_at: i64,
}

impl RawTurn {
    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(RawTurn {
            id: r.get(0)?,
            session_id: r.get(1)?,
            ordinal: r.get(2)?,
            prompt: r.get(3)?,
            state: r.get(4)?,
            attempts: r.get(5)?,
            created_at: r.get(6)?,
        })
    }

    fn into_record(self) -> Result<TurnRecord, RepoError> {
        let state = PracticeState::parse(&self.state)
            .ok_or_else(|| RepoError::Backend(format!("未知状态: {}", self.state)))?;
        Ok(TurnRecord {
            id: self.id,
            session_id: self.session_id,
            ordinal: self.ordinal,
            prompt: self.prompt,
            state,
            attempts: self.attempts,
            created_at: self.created_at,
        })
    }
}

struct RawScore {
    id: String,
    turn_id: String,
    attempt: u32,
    total: u8,
    verdict: String,
    dimensions_json: String,
    model_id: String,
    created_at: i64,
    upgrade: Option<String>,
    alternatives_json: String,
}

impl RawScore {
    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(RawScore {
            id: r.get(0)?,
            turn_id: r.get(1)?,
            attempt: r.get(2)?,
            total: r.get(3)?,
            verdict: r.get(4)?,
            dimensions_json: r.get(5)?,
            model_id: r.get(6)?,
            created_at: r.get(7)?,
            upgrade: r.get(8)?,
            alternatives_json: r.get(9)?,
        })
    }

    fn into_record(self) -> Result<ScoreRecord, RepoError> {
        let verdict = Verdict::parse(&self.verdict)
            .ok_or_else(|| RepoError::Backend(format!("未知判定: {}", self.verdict)))?;
        let dimensions = serde_json::from_str(&self.dimensions_json)
            .map_err(|e| RepoError::Backend(format!("维度 JSON 损坏: {e}")))?;
        let alternatives = serde_json::from_str(&self.alternatives_json)
            .map_err(|e| RepoError::Backend(format!("备选说法 JSON 损坏: {e}")))?;
        Ok(ScoreRecord {
            id: self.id,
            turn_id: self.turn_id,
            attempt: self.attempt,
            total: self.total,
            verdict,
            dimensions,
            model_id: self.model_id,
            created_at: self.created_at,
            upgrade: self.upgrade,
            alternatives,
        })
    }
}

const TURN_COLS: &str = "id, session_id, ordinal, prompt, state, attempts, created_at";
const SCORE_COLS: &str =
    "id, turn_id, attempt, total, verdict, dimensions_json, model_id, created_at, upgrade, alternatives_json";

impl SessionRepo for SqliteRepo {
    fn create_session(
        &mut self,
        topic: &str,
        config_version: &str,
        at: i64,
        role: Option<RoleId>,
        mode: SessionMode,
        target_language: Language,
        ui_language: UiLanguage,
    ) -> Result<Session, RepoError> {
        let session = Session {
            id: new_id("ses"),
            topic: topic.to_string(),
            config_version: config_version.to_string(),
            started_at: at,
            pinned: false,
            role,
            mode,
            target_language,
            ui_language,
            // 新会话还没有任何一轮，自然没有分数。
            last_score: None,
        };
        self.conn
            .execute(
                "INSERT INTO sessions (id, topic, config_version, started_at, role, mode,
                    target_language, ui_language)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    &session.id,
                    &session.topic,
                    &session.config_version,
                    session.started_at,
                    session.role.map(|r| r.as_str().to_string()),
                    session.mode.as_str(),
                    session.target_language.as_str(),
                    session.ui_language.as_str()
                ],
            )
            .map_err(backend)?;
        Ok(session)
    }

    fn set_session_role(
        &mut self,
        session_id: &str,
        role: Option<RoleId>,
    ) -> Result<(), RepoError> {
        self.conn
            .execute(
                "UPDATE sessions SET role = ?2 WHERE id = ?1",
                params![session_id, role.map(|r| r.as_str().to_string())],
            )
            .map_err(backend)?;
        Ok(())
    }

    fn create_turn(
        &mut self,
        session_id: &str,
        ordinal: u32,
        prompt: &str,
        at: i64,
    ) -> Result<TurnRecord, RepoError> {
        let turn = TurnRecord {
            id: new_id("trn"),
            session_id: session_id.to_string(),
            ordinal,
            prompt: prompt.to_string(),
            state: PracticeState::Idle,
            attempts: 0,
            created_at: at,
        };
        self.conn
            .execute(
                "INSERT INTO turns (id, session_id, ordinal, prompt, state, attempts, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    &turn.id,
                    &turn.session_id,
                    turn.ordinal,
                    &turn.prompt,
                    turn.state.as_str(),
                    turn.attempts,
                    turn.created_at
                ],
            )
            .map_err(backend)?;
        Ok(turn)
    }

    fn save_turn_state(
        &mut self,
        turn_id: &str,
        state: PracticeState,
        attempts: u32,
    ) -> Result<(), RepoError> {
        let changed = self
            .conn
            .execute(
                "UPDATE turns SET state = ?2, attempts = ?3 WHERE id = ?1",
                params![turn_id, state.as_str(), attempts],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(RepoError::NotFound(turn_id.to_string()));
        }
        Ok(())
    }

    fn append_score(&mut self, score: &ScoreRecord) -> Result<(), RepoError> {
        let dims = serde_json::to_string(&score.dimensions)
            .map_err(|e| RepoError::Backend(format!("维度序列化失败: {e}")))?;
        let alts = serde_json::to_string(&score.alternatives)
            .map_err(|e| RepoError::Backend(format!("备选说法序列化失败: {e}")))?;
        self.conn
            .execute(
                "INSERT INTO scores (id, turn_id, attempt, total, verdict, dimensions_json, model_id, created_at, upgrade, alternatives_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    &score.id,
                    &score.turn_id,
                    score.attempt,
                    score.total,
                    score.verdict.as_str(),
                    dims,
                    &score.model_id,
                    score.created_at,
                    &score.upgrade,
                    alts
                ],
            )
            .map_err(backend)?;
        Ok(())
    }

    fn append_message(&mut self, message: &MessageRecord) -> Result<(), RepoError> {
        self.conn
            .execute(
                "INSERT INTO messages (id, turn_id, role, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    &message.id,
                    &message.turn_id,
                    &message.role,
                    &message.content,
                    message.created_at
                ],
            )
            .map_err(backend)?;
        Ok(())
    }

    /// 一轮练习的落库：会话/轮次/消息/打分/轮次状态在同一个事务里完成。
    ///
    /// 任何一步失败都整体回滚，不会留下「有消息没分数」的孤儿记录，
    /// 也不会在会话列表里出现没有内容的幽灵会话。
    fn persist_turn(&mut self, write: TurnWrite<'_>) -> Result<PersistedTurn, RepoError> {
        let tx = self.conn.transaction().map_err(backend)?;

        let session_id = match (write.session_id, write.new_session) {
            (Some(id), _) => id.to_string(),
            (None, Some(spec)) => {
                let id = new_id("ses");
                tx.execute(
                    "INSERT INTO sessions (id, topic, config_version, started_at, target_language, ui_language)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        &id,
                        spec.topic,
                        spec.config_version,
                        spec.at,
                        spec.target_language.as_str(),
                        spec.ui_language.as_str()
                    ],
                )
                .map_err(backend)?;
                id
            }
            (None, None) => {
                return Err(RepoError::Backend(
                    "落库失败：既没有已有会话，也没有新建会话的参数".into(),
                ))
            }
        };

        let (turn_id, ordinal) = match (write.turn_id, write.new_turn) {
            (Some(id), _) => (id.to_string(), write.ordinal),
            (None, Some(spec)) => {
                let id = new_id("trn");
                tx.execute(
                    "INSERT INTO turns (id, session_id, ordinal, prompt, state, attempts, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        &id,
                        &session_id,
                        spec.ordinal,
                        spec.prompt,
                        PracticeState::Idle.as_str(),
                        0,
                        spec.at
                    ],
                )
                .map_err(backend)?;
                (id, spec.ordinal)
            }
            (None, None) => {
                return Err(RepoError::Backend(
                    "落库失败：既没有已有轮次，也没有新建轮次的参数".into(),
                ))
            }
        };

        tx.execute(
            "INSERT INTO messages (id, turn_id, role, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                new_id("msg"),
                &turn_id,
                write.role,
                write.content,
                write.at
            ],
        )
        .map_err(backend)?;

        let dims = serde_json::to_string(write.score.dimensions)
            .map_err(|e| RepoError::Backend(format!("维度序列化失败: {e}")))?;
        let alts = serde_json::to_string(write.score.alternatives)
            .map_err(|e| RepoError::Backend(format!("备选说法序列化失败: {e}")))?;
        tx.execute(
            "INSERT INTO scores (id, turn_id, attempt, total, verdict, dimensions_json, model_id, created_at, upgrade, alternatives_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                new_id("scr"),
                &turn_id,
                write.score.attempt,
                write.score.total,
                write.score.verdict.as_str(),
                dims,
                write.score.model_id,
                write.at,
                write.score.upgrade,
                alts
            ],
        )
        .map_err(backend)?;

        let changed = tx
            .execute(
                "UPDATE turns SET state = ?2, attempts = ?3 WHERE id = ?1",
                params![&turn_id, write.state.as_str(), write.attempts],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(RepoError::NotFound(turn_id));
        }

        tx.commit().map_err(backend)?;

        Ok(PersistedTurn {
            session_id,
            turn_id,
            ordinal,
        })
    }

    fn latest_turn(&self, session_id: &str) -> Result<Option<TurnRecord>, RepoError> {
        let raw = self
            .conn
            .query_row(
                &format!("SELECT {TURN_COLS} FROM turns WHERE session_id = ?1 ORDER BY ordinal DESC LIMIT 1"),
                params![session_id],
                RawTurn::from_row,
            )
            .optional()
            .map_err(backend)?;
        raw.map(RawTurn::into_record).transpose()
    }

    fn list_turns(&self, session_id: &str) -> Result<Vec<TurnRecord>, RepoError> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {TURN_COLS} FROM turns WHERE session_id = ?1 ORDER BY ordinal ASC"
            ))
            .map_err(backend)?;
        let rows = stmt
            .query_map(params![session_id], RawTurn::from_row)
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;
        rows.into_iter().map(RawTurn::into_record).collect()
    }

    fn list_messages(&self, session_id: &str) -> Result<Vec<MessageRecord>, RepoError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.id, m.turn_id, m.role, m.content, m.created_at
                 FROM messages m
                 JOIN turns t ON t.id = m.turn_id
                 WHERE t.session_id = ?1
                 ORDER BY m.created_at ASC, m.id ASC",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok(MessageRecord {
                    id: r.get(0)?,
                    turn_id: r.get(1)?,
                    role: r.get(2)?,
                    content: r.get(3)?,
                    created_at: r.get(4)?,
                })
            })
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;
        Ok(rows)
    }

    fn list_scores(&self, session_id: &str) -> Result<Vec<ScoreRecord>, RepoError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT s.id, s.turn_id, s.attempt, s.total, s.verdict,
                        s.dimensions_json, s.model_id, s.created_at, s.upgrade, s.alternatives_json
                 FROM scores s
                 JOIN turns t ON t.id = s.turn_id
                 WHERE t.session_id = ?1
                 ORDER BY s.created_at ASC, s.attempt ASC",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map(params![session_id], RawScore::from_row)
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;
        rows.into_iter().map(RawScore::into_record).collect()
    }

    fn last_score(&self, turn_id: &str) -> Result<Option<ScoreRecord>, RepoError> {
        let raw = self
            .conn
            .query_row(
                &format!(
                    "SELECT {SCORE_COLS} FROM scores WHERE turn_id = ?1
                     ORDER BY created_at DESC, attempt DESC LIMIT 1"
                ),
                params![turn_id],
                RawScore::from_row,
            )
            .optional()
            .map_err(backend)?;
        raw.map(RawScore::into_record).transpose()
    }

    fn score_count(&self, turn_id: &str) -> Result<u32, RepoError> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM scores WHERE turn_id = ?1",
                params![turn_id],
                |r| r.get(0),
            )
            .map_err(backend)
    }

    fn low_score_turns(&self, below: u8, limit: usize) -> Result<Vec<TurnRecord>, RepoError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT t.id, t.session_id, t.ordinal, t.prompt, t.state, t.attempts, t.created_at
                 FROM turns t
                 JOIN scores s ON s.turn_id = t.id
                 WHERE s.total < ?1
                   AND s.created_at = (SELECT MAX(s2.created_at) FROM scores s2 WHERE s2.turn_id = t.id)
                 GROUP BY t.id
                 ORDER BY MAX(s.created_at) DESC
                 LIMIT ?2",
            )
            .map_err(backend)?;

        let rows = stmt
            .query_map(params![below, limit as i64], RawTurn::from_row)
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;

        rows.into_iter().map(RawTurn::into_record).collect()
    }

    fn list_sessions(
        &self,
        limit: usize,
        sort: SessionSort,
        filter: SessionFilter,
    ) -> Result<Vec<Session>, RepoError> {
        let (sql, values) = build_session_query(None, sort, filter, limit);
        let mut stmt = self.conn.prepare(&sql).map_err(backend)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), session_from_row)
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;
        Ok(rows)
    }

    fn get_session(&self, session_id: &str) -> Result<Option<Session>, RepoError> {
        let sql = format!(
            "SELECT id, topic, config_version, started_at, pinned, role, mode,
                target_language, ui_language, {last_score_sql}
             FROM sessions WHERE id = ?1",
            last_score_sql = LAST_SCORE_SQL,
        );
        self.conn
            .query_row(&sql, params![session_id], session_from_row)
            .optional()
            .map_err(backend)
    }

    fn search_sessions(
        &self,
        query: &str,
        limit: usize,
        sort: SessionSort,
        filter: SessionFilter,
    ) -> Result<Vec<Session>, RepoError> {
        let (sql, values) = build_session_query(Some(query), sort, filter, limit);
        let mut stmt = self.conn.prepare(&sql).map_err(backend)?;
        let rows = stmt
            .query_map(params_from_iter(values.iter()), session_from_row)
            .map_err(backend)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(backend)?;
        Ok(rows)
    }

    fn rename_session(&mut self, session_id: &str, topic: &str) -> Result<Session, RepoError> {
        let changed = self
            .conn
            .execute(
                "UPDATE sessions SET topic = ?2 WHERE id = ?1",
                params![session_id, topic],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(RepoError::NotFound(session_id.to_string()));
        }
        self.get_session(session_id)?
            .ok_or_else(|| RepoError::NotFound(session_id.to_string()))
    }

    fn set_session_pinned(&mut self, session_id: &str, pinned: bool) -> Result<Session, RepoError> {
        let changed = self
            .conn
            .execute(
                "UPDATE sessions SET pinned = ?2 WHERE id = ?1",
                params![session_id, pinned],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(RepoError::NotFound(session_id.to_string()));
        }
        self.get_session(session_id)?
            .ok_or_else(|| RepoError::NotFound(session_id.to_string()))
    }

    fn delete_session(&mut self, session_id: &str) -> Result<(), RepoError> {
        let tx = self.conn.transaction().map_err(backend)?;
        let exists: Option<String> = tx
            .query_row(
                "SELECT id FROM sessions WHERE id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(backend)?;
        if exists.is_none() {
            return Err(RepoError::NotFound(session_id.to_string()));
        }

        // 子表按 turn 归属删除，显式清理，不依赖调用方是否开启外键。
        tx.execute(
            "DELETE FROM scores WHERE turn_id IN (SELECT id FROM turns WHERE session_id = ?1)",
            params![session_id],
        )
        .map_err(backend)?;
        tx.execute(
            "DELETE FROM messages WHERE turn_id IN (SELECT id FROM turns WHERE session_id = ?1)",
            params![session_id],
        )
        .map_err(backend)?;
        tx.execute(
            "DELETE FROM turns WHERE session_id = ?1",
            params![session_id],
        )
        .map_err(backend)?;
        tx.execute("DELETE FROM sessions WHERE id = ?1", params![session_id])
            .map_err(backend)?;
        tx.commit().map_err(backend)?;
        Ok(())
    }
}
