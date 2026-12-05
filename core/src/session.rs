//! 会话领域模型与持久化端口。
//!
//! 这里只定义「有什么」和「能做什么」，不关心底层是 SQLite、内存还是文件。
//! 具体实现放在 `opensay-store`，测试时可用内存实现。

use crate::scoring::{DimensionScore, Verdict};
use crate::state::PracticeState;
use serde::{Deserialize, Serialize};

pub type Id = String;

/// 一次连续的练习会话。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: Id,
    pub topic: String,
    /// 创建时的配置版本，保证旧记录可解释。
    pub config_version: String,
    pub started_at: i64,
}

/// 一轮练习：用户说一句 → 打分 → 修改 → 达标。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnRecord {
    pub id: Id,
    pub session_id: Id,
    pub ordinal: u32,
    /// 本轮题目 / 提示语。
    pub prompt: String,
    pub state: PracticeState,
    pub attempts: u32,
    pub created_at: i64,
}

/// 一条对话消息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageRecord {
    pub id: Id,
    pub turn_id: Id,
    /// `user` / `assistant`
    pub role: String,
    pub content: String,
    pub created_at: i64,
}

/// 恢复会话所需的完整历史：轮次、消息与打分。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionHistory {
    pub turns: Vec<TurnRecord>,
    pub messages: Vec<MessageRecord>,
    pub scores: Vec<ScoreRecord>,
}

/// 一次打分。**不可变**：只追加，不覆盖。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreRecord {
    pub id: Id,
    pub turn_id: Id,
    /// 本轮第几次提交。
    pub attempt: u32,
    pub total: u8,
    pub verdict: Verdict,
    pub dimensions: Vec<DimensionScore>,
    /// 产生该分数的模型，用于 A/B 与归因。
    pub model_id: String,
    pub created_at: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error("记录不存在: {0}")]
    NotFound(String),
    #[error("存储后端错误: {0}")]
    Backend(String),
}

/// 持久化端口。同步接口——本地 SQLite 足够快，无需 async。
pub trait SessionRepo {
    fn create_session(
        &mut self,
        topic: &str,
        config_version: &str,
        at: i64,
    ) -> Result<Session, RepoError>;

    fn create_turn(
        &mut self,
        session_id: &str,
        ordinal: u32,
        prompt: &str,
        at: i64,
    ) -> Result<TurnRecord, RepoError>;

    fn save_turn_state(
        &mut self,
        turn_id: &str,
        state: PracticeState,
        attempts: u32,
    ) -> Result<(), RepoError>;

    fn append_score(&mut self, score: &ScoreRecord) -> Result<(), RepoError>;

    fn append_message(&mut self, message: &MessageRecord) -> Result<(), RepoError>;

    /// 会话下最新的一轮，用于恢复。
    fn latest_turn(&self, session_id: &str) -> Result<Option<TurnRecord>, RepoError>;

    /// 会话的全部轮次，按 ordinal 升序。
    fn list_turns(&self, session_id: &str) -> Result<Vec<TurnRecord>, RepoError>;

    /// 会话的全部消息，按时间升序。
    fn list_messages(&self, session_id: &str) -> Result<Vec<MessageRecord>, RepoError>;

    /// 会话的全部打分，按时间升序。
    fn list_scores(&self, session_id: &str) -> Result<Vec<ScoreRecord>, RepoError>;

    /// 某轮最新一次打分。
    fn last_score(&self, turn_id: &str) -> Result<Option<ScoreRecord>, RepoError>;

    fn score_count(&self, turn_id: &str) -> Result<u32, RepoError>;

    /// 错题本：总分低于阈值的轮次，按最近打分倒序。
    fn low_score_turns(&self, below: u8, limit: usize) -> Result<Vec<TurnRecord>, RepoError>;

    fn list_sessions(&self, limit: usize) -> Result<Vec<Session>, RepoError>;

    /// 按 id 读取会话；不存在返回 `None`。
    fn get_session(&self, session_id: &str) -> Result<Option<Session>, RepoError>;

    /// 按话题子串搜索会话（大小写不敏感），按开始时间倒序。
    fn search_sessions(&self, query: &str, limit: usize) -> Result<Vec<Session>, RepoError>;

    /// 重命名话题，返回更新后的记录；不存在返回 [`RepoError::NotFound`]。
    fn rename_session(&mut self, session_id: &str, topic: &str) -> Result<Session, RepoError>;

    /// 删除会话及其全部轮次、消息与打分；不存在返回 [`RepoError::NotFound`]。
    fn delete_session(&mut self, session_id: &str) -> Result<(), RepoError>;
}
