//! 会话领域模型与持久化端口。
//!
//! 这里只定义「有什么」和「能做什么」，不关心底层是 SQLite、内存还是文件。
//! 具体实现放在 `opensay-store`，测试时可用内存实现。

use crate::config::{Language, UiLanguage};
use crate::roles::RoleId;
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
    /// 置顶：始终排在列表最前。
    pub pinned: bool,
    /// 这段对话的对象（妈妈 / 爸爸 / 老师 / 同学 / 鹦鹉）。
    ///
    /// 记在会话上而不是只记在配置里：换人之后回头看旧记录，
    /// 仍然知道当时是在跟谁说话。
    pub role: Option<RoleId>,
    /// 这段对话是陪练、助力还是翻译。
    pub mode: SessionMode,
    /// Target language fixed at creation; restoring must not rewrite it.
    pub target_language: Language,
    /// UI / coach-note language fixed at creation.
    pub ui_language: UiLanguage,
    /// 这段练习最后一次拿到的总分（没有打分时为 None）。
    ///
    /// 记在会话上，会话列表就能直接显示「这段练得怎么样」——
    /// 只看话题标题是看不出好坏的，而分数才是练习App里最该被看见的信息。
    pub last_score: Option<u8>,
}

/// 会话模式：陪练（有打分、单次提交即反馈）、助力（只聊天，气泡下给更优表达）
/// 与翻译（母语进、目标语言出）。
///
/// 三种模式是**三段独立的对话**：切换模式不应该把上一段的上下文带过来，
/// 所以模式要落在会话上，而不是界面上的一个开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    /// 陪练模式：打分、改写、单次提交后直接续聊。
    #[default]
    Coach,
    /// 助力模式：只做语言交流，不打分；用户每发一句，气泡下给出更高级、
    /// 更地道的表达，对方直接续聊并可能提问引导。
    Boost,
    /// 翻译模式：用户用母语说话，系统在气泡下给出目标语言译文，
    /// 对方角色直接用目标语言接着聊。不打分、不改写。
    Translate,
    /// Writing mode: one session is one article, each accepted paragraph is a message pair.
    Writing,
}

impl SessionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionMode::Coach => "coach",
            SessionMode::Boost => "boost",
            SessionMode::Translate => "translate",
            SessionMode::Writing => "writing",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "coach" => Some(SessionMode::Coach),
            // 旧数据里存的是「free」；保留别名，老会话恢复时不会掉回陪练。
            "boost" | "free" => Some(SessionMode::Boost),
            "translate" => Some(SessionMode::Translate),
            "writing" => Some(SessionMode::Writing),
            _ => None,
        }
    }

    /// 这个模式是否走练习状态机（只有陪练打分）。
    pub fn is_scored(self) -> bool {
        matches!(self, SessionMode::Coach)
    }

    /// 这个模式是否要为用户的话生成目标语言译文。
    pub fn needs_translation(self) -> bool {
        matches!(self, SessionMode::Translate)
    }
}

/// 会话列表排序方式。置顶会话始终优先于排序规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSort {
    /// 最近创建优先（默认）。
    Recent,
    /// 最早创建优先。
    Oldest,
    /// 按话题名称字典序。
    Topic,
}

impl SessionSort {
    /// 解析前端 / CLI 传入的排序串；空串回退到最近优先。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "recent" => Some(SessionSort::Recent),
            "oldest" => Some(SessionSort::Oldest),
            "topic" => Some(SessionSort::Topic),
            _ => None,
        }
    }
}

/// 会话列表筛选条件，可与关键词搜索组合。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionFilter {
    /// 不筛选。
    All,
    /// 只看置顶。
    Pinned,
    /// 存在低于该分数的轮次。
    LowScore(u8),
    /// 开始时间不早于该 Unix 毫秒。
    Since(i64),
    /// 只看某种模式的会话（陪练 / 助力 / 翻译）。
    ///
    /// 两种模式是**两段独立的对话**，界面切模式时靠它找出那一段最近的历史。
    Mode(SessionMode),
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
    /// `user` / `assistant` / `hint`。
    ///
    /// `hint` 是陪练里那个说中文的提示助手：它落库、能在历史里回看，
    /// 但不属于英语对话上下文（恢复会话时只取 `user` / `assistant`）。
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

/// 长期进步视图里的单次打分；只带展示需要的字段，避免把整份历史推给前端。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressScore {
    /// 打分时间（Unix 毫秒），由前端按本地时区分日聚合。
    pub at: i64,
    pub total: u8,
    pub dimensions: Vec<DimensionScore>,
    /// 判定：决定这一轮算不算「通关」。
    ///
    /// 达标线会随配置变动，所以历史皇冠数不能靠分数反推，
    /// 必须带上当时落库的权威判定。
    pub verdict: Verdict,
}

/// 跨会话的长期进步数据。`scores` 按时间升序。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressOverview {
    pub sessions: usize,
    pub turns: usize,
    pub scores: Vec<ProgressScore>,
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
    /// 当时给出的「升级表达」：回头看旧记录也能照抄。
    #[serde(default)]
    pub upgrade: Option<String>,
    /// 当时给出的备选说法。
    #[serde(default)]
    pub alternatives: Vec<String>,
}

/// 错题本条目：低分轮次 + 该轮最近一次打分 + 所属话题。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MistakeItem {
    pub turn: TurnRecord,
    pub score: Option<ScoreRecord>,
    pub topic: String,
}

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error("记录不存在: {0}")]
    NotFound(String),
    #[error("存储后端错误: {0}")]
    Backend(String),
}

/// 新建会话所需的参数。
#[derive(Debug, Clone, Copy)]
pub struct SessionSpec<'a> {
    pub topic: &'a str,
    pub config_version: &'a str,
    pub at: i64,
    /// 本次会话的对话对象；留空表示用默认角色。
    pub role: Option<RoleId>,
    /// 本次会话的模式（陪练 / 助力 / 翻译）。
    pub mode: SessionMode,
    /// Target language taken from config at creation time.
    pub target_language: Language,
    /// UI / coach-note language taken from config at creation time.
    pub ui_language: UiLanguage,
}

/// 新建轮次所需的参数。
#[derive(Debug, Clone, Copy)]
pub struct TurnSpec<'a> {
    pub ordinal: u32,
    pub prompt: &'a str,
    pub at: i64,
}

/// 一次打分的落库内容。主键与时间戳由仓储生成，调用方不必关心。
#[derive(Debug, Clone)]
pub struct ScoreWrite<'a> {
    pub attempt: u32,
    pub total: u8,
    pub verdict: Verdict,
    pub dimensions: &'a [DimensionScore],
    pub model_id: &'a str,
    /// 这一轮的「升级表达」；没有就留空。
    pub upgrade: Option<&'a str>,
    /// 这一轮的备选说法。
    pub alternatives: &'a [String],
}

/// 一轮练习的落库请求。
///
/// `session_id` / `turn_id` 为 `None` 表示需要新建，对应的 `new_session` /
/// `new_turn` 必须给出参数。
#[derive(Debug, Clone)]
pub struct TurnWrite<'a> {
    /// 沿用已有会话时的 id。
    pub session_id: Option<&'a str>,
    /// 需要新建会话时的参数。
    pub new_session: Option<SessionSpec<'a>>,
    /// 沿用已有轮次时的 id。
    pub turn_id: Option<&'a str>,
    /// 需要新建轮次时的参数。
    pub new_turn: Option<TurnSpec<'a>>,
    /// 沿用已有轮次时的轮次序号。
    pub ordinal: u32,
    /// 用户消息的角色与内容。
    pub role: &'a str,
    pub content: &'a str,
    /// 打分内容。
    pub score: ScoreWrite<'a>,
    /// 轮次结束后的状态与提交次数。
    pub state: PracticeState,
    pub attempts: u32,
    /// 消息与打分的落库时间。
    pub at: i64,
}

/// 一次事务落库后实际使用的会话与轮次。
#[derive(Debug, Clone)]
pub struct PersistedTurn {
    pub session_id: Id,
    pub turn_id: Id,
    pub ordinal: u32,
}

/// 持久化端口。同步接口——本地 SQLite 足够快，无需 async。
pub trait SessionRepo {
    /// 参数是会话创建时的一次性快照，拆成参数对象只会多一层搬运。
    #[allow(clippy::too_many_arguments)]
    fn create_session(
        &mut self,
        topic: &str,
        config_version: &str,
        at: i64,
        role: Option<RoleId>,
        mode: SessionMode,
        target_language: Language,
        ui_language: UiLanguage,
    ) -> Result<Session, RepoError>;

    /// 换陪练对象时同步更新当前会话的记录。
    fn set_session_role(&mut self, session_id: &str, role: Option<RoleId>)
        -> Result<(), RepoError>;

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

    /// 原子写入一轮练习：按需新建会话与轮次，再写入用户消息、打分与轮次状态。
    ///
    /// 四步写入必须同进同退：分开写时中途失败会留下「有消息没分数」的孤儿记录，
    /// 也会在会话列表里出现没有内容的幽灵会话。
    fn persist_turn(&mut self, write: TurnWrite<'_>) -> Result<PersistedTurn, RepoError>;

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

    fn list_sessions(
        &self,
        limit: usize,
        sort: SessionSort,
        filter: SessionFilter,
    ) -> Result<Vec<Session>, RepoError>;

    /// 按 id 读取会话；不存在返回 `None`。
    fn get_session(&self, session_id: &str) -> Result<Option<Session>, RepoError>;

    /// 按话题子串搜索会话（大小写不敏感），置顶优先，再按 `sort` 排序。
    fn search_sessions(
        &self,
        query: &str,
        limit: usize,
        sort: SessionSort,
        filter: SessionFilter,
    ) -> Result<Vec<Session>, RepoError>;

    /// 重命名话题，返回更新后的记录；不存在返回 [`RepoError::NotFound`]。
    fn rename_session(&mut self, session_id: &str, topic: &str) -> Result<Session, RepoError>;

    /// 置顶 / 取消置顶，返回更新后的记录；不存在返回 [`RepoError::NotFound`]。
    fn set_session_pinned(&mut self, session_id: &str, pinned: bool) -> Result<Session, RepoError>;

    /// 删除会话及其全部轮次、消息与打分；不存在返回 [`RepoError::NotFound`]。
    fn delete_session(&mut self, session_id: &str) -> Result<(), RepoError>;
}

#[cfg(test)]
mod tests {
    use super::{SessionMode, SessionSort};

    #[test]
    fn sort_parse_accepts_known_values_and_defaults_empty() {
        assert_eq!(SessionSort::parse(""), Some(SessionSort::Recent));
        assert_eq!(SessionSort::parse("recent"), Some(SessionSort::Recent));
        assert_eq!(SessionSort::parse("OLDEST"), Some(SessionSort::Oldest));
        assert_eq!(SessionSort::parse(" topic "), Some(SessionSort::Topic));
        assert_eq!(SessionSort::parse("unknown"), None);
    }

    /// 模式默认是陪练：旧库里没有 mode 列的记录都按陪练算。
    #[test]
    fn mode_defaults_to_coach() {
        assert_eq!(SessionMode::default(), SessionMode::Coach);
    }

    #[test]
    fn mode_round_trips_through_its_text_form() {
        for mode in [
            SessionMode::Coach,
            SessionMode::Boost,
            SessionMode::Translate,
            SessionMode::Writing,
        ] {
            assert_eq!(SessionMode::parse(mode.as_str()), Some(mode));
        }
    }

    /// 只有陪练打分；助力、翻译与写作都不进状态机。
    #[test]
    fn only_coach_is_scored() {
        assert!(SessionMode::Coach.is_scored());
        assert!(!SessionMode::Boost.is_scored());
        assert!(!SessionMode::Translate.is_scored());
        assert!(!SessionMode::Writing.is_scored());
        // 翻译模式要为用户气泡生成译文，其余模式不要。
        assert!(SessionMode::Translate.needs_translation());
        assert!(!SessionMode::Coach.needs_translation());
        assert!(!SessionMode::Boost.needs_translation());
        assert!(!SessionMode::Writing.needs_translation());
    }

    /// 旧库里的 `free` 是助力模式的前身：恢复老会话时不能掉回陪练。
    #[test]
    fn legacy_free_text_maps_to_boost() {
        assert_eq!(SessionMode::parse("free"), Some(SessionMode::Boost));
        assert_ne!(SessionMode::parse("free"), Some(SessionMode::Coach));
    }

    #[test]
    fn unknown_mode_text_is_rejected() {
        assert_eq!(SessionMode::parse("chatting"), None);
        assert_eq!(SessionMode::parse(""), None);
    }
}
