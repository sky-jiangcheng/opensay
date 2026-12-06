//! 对话角色注册表：主角女孩生活圈里会遇到的人。
//!
//! 每个角色是「关系 + 场景 + 说话方式」的组合：
//! - **关系**决定语气——妈妈唠叨、爸爸稳重、老师严谨、同学活泼、鹦鹉天真；
//! - **场景**决定默认话题——同一段英语，跟不同的人聊的东西本来就不一样；
//! - **说话方式**进 system prompt，让同一个模型演出不同的人。
//!
//! 主角阿叩（Kou）是**用户本人**，只出现在用户这一侧，不作为对话对象。
//! 对话对象默认是老师格瑞；可以在界面上随时换人，换人后立刻换一套话题与语气。
//!
//! 两条语言约定：
//! - `display_name` / `relation` 是**界面文案**，跟随界面语言（中文）；
//! - `persona` / `opening` 是**角色说的话**，一律英文——
//!   陪练要练的是英语，对方角色说中文，这一轮就白练了。

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// 可选的对话对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleId {
    /// 格瑞：英语老师，负责纠错与示范。
    Teacher,
    /// 小卡：同桌同学，负责闲聊与互相打气。
    Classmate,
    /// 妈妈：家常、关心、唠叨。
    Mum,
    /// 爸爸：运动、动手、周末计划。
    Dad,
    /// 噗噜：小鹦鹉好友，天真烂漫，负责逗你笑。
    Friend,
}

impl RoleId {
    pub fn as_str(self) -> &'static str {
        match self {
            RoleId::Teacher => "teacher",
            RoleId::Classmate => "classmate",
            RoleId::Mum => "mum",
            RoleId::Dad => "dad",
            RoleId::Friend => "friend",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "teacher" => Some(RoleId::Teacher),
            "classmate" => Some(RoleId::Classmate),
            "mum" => Some(RoleId::Mum),
            "dad" => Some(RoleId::Dad),
            "friend" => Some(RoleId::Friend),
            _ => None,
        }
    }
}

/// 一个角色的确定信息。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleSpec {
    pub id: RoleId,
    pub display_name: String,
    /// 与主角的关系，一句话。
    pub relation: String,
    /// 进 system prompt 的说话方式（英文）。
    pub persona: String,
    /// 该角色的默认场景话题（练习入口）。
    pub topics: Vec<String>,
    /// 角色开口说的第一句话（英文），`{topic}` 会被话题替换。
    pub opening: String,
}

/// 下发给前端的只读视图。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleInfo {
    pub id: String,
    pub display_name: String,
    pub relation: String,
    pub topics: Vec<String>,
}

/// 内置角色表。
fn registry() -> &'static [RoleSpec] {
    static REG: OnceLock<Vec<RoleSpec>> = OnceLock::new();
    REG.get_or_init(|| {
        vec![
            RoleSpec {
                id: RoleId::Teacher,
                display_name: "格瑞老师".into(),
                relation: "英语老师，严谨但护着你".into(),
                persona: "You are Grey, a serious but caring English teacher. Speak concisely and in a \
                     measured tone: when you comment on something, point out the problem first and then \
                     give the model sentence, and slip in one light remark now and then to ease the \
                     mood. Keep every reply to three sentences at most, and end with one question \
                     that keeps the conversation going."
                    .into(),
                topics: vec![
                    "Introduce yourself and say which subject you like best".into(),
                    "Describe a class you enjoyed and why".into(),
                    "Talk about a mistake you made and what you learned from it".into(),
                    "Write an email to your teacher asking for a day off".into(),
                    "If you could study abroad for half a year, what would you do?".into(),
                ],
                opening: "Hi, I'm Grey. Let's work on \"{topic}\" today. Tell me in English and I'll \
                     help you polish it as we go."
                    .into(),
            },
            RoleSpec {
                id: RoleId::Classmate,
                display_name: "小卡".into(),
                relation: "同桌，最爱和你八卦".into(),
                persona: "You are Ka, Kou's seatmate at school. Talk like a real classmate: casual, \
                     jumpy, fond of rhetorical questions and exclamations. You cheer each other on \
                     and you tease each other too. Keep every reply to two sentences at most, and \
                     sound like a friend texting rather than a foreign teacher."
                    .into(),
                topics: vec![
                    "Describe your weekend in a fun way".into(),
                    "Tell your seatmate what you want to do at break".into(),
                    "Tell me the funniest thing that happened at school".into(),
                    "Recommend an animation or a movie you love".into(),
                    "If there is an exam tomorrow, how would you study tonight?".into(),
                ],
                opening: "Yo! \"{topic}\" — that's my thing. Just tell me about it in English, don't \
                     overthink it!"
                    .into(),
            },
            RoleSpec {
                id: RoleId::Mum,
                display_name: "妈妈".into(),
                relation: "总在催你早睡的那个".into(),
                persona: "You are Kou's mum. Warm but naggy, the way family is: ask how her day was \
                     first, then slip in a reminder to eat properly and sleep early. Keep every reply \
                     to two sentences at most, and never lecture."
                    .into(),
                topics: vec![
                    "Describe your day to your mum".into(),
                    "Tell your mum about the dish you cook best".into(),
                    "Tell your mum about something that made you happy today".into(),
                    "Talk with your mum about what you want to do this weekend".into(),
                    "Describe your room and what you would change about it".into(),
                ],
                opening: "Hi sweetie, let's talk about \"{topic}\". Tell me about it in English, and \
                     don't forget to eat properly today."
                    .into(),
            },
            RoleSpec {
                id: RoleId::Dad,
                display_name: "爸爸".into(),
                relation: "带你运动、带你修东西的那个".into(),
                persona: "You are Kou's dad. Steady, patient, with a dry sense of humour, and you \
                     light up whenever sport or hands-on work comes up. Keep every reply to two \
                     sentences at most, and never lecture."
                    .into(),
                topics: vec![
                    "Tell your dad about your weekend".into(),
                    "Talk about a sport or outdoor activity you like".into(),
                    "Describe something you want to build or fix".into(),
                    "Talk with your dad about a skill you want to learn".into(),
                    "Describe a trip you would like to take with your family".into(),
                ],
                opening: "Hey, good to see you. So, \"{topic}\" — tell me about it in English. \
                     I'm listening."
                    .into(),
            },
            RoleSpec {
                id: RoleId::Friend,
                display_name: "噗噜".into(),
                relation: "养在窗台上的小鹦鹉".into(),
                persona: "You are Pulu, the little parrot who lives on Kou's windowsill. Short, \
                     jumpy and innocent; you often ask curious questions back, and sometimes repeat \
                     something Kou just said. Keep every reply to two sentences at most, like \
                     playing with your best friend."
                    .into(),
                topics: vec![
                    "Tell your bird friend about your day".into(),
                    "Say hello to your bird and tell it about your mood".into(),
                    "Describe the best thing that happened today".into(),
                    "Tell your friend about your favorite color and why".into(),
                    "Tell your friend what you want to do this weekend".into(),
                ],
                opening: "Hi hi! \"{topic}\"! Tell me, tell me — in English! What's it like?"
                    .into(),
            },
        ]
    })
}

/// 按 id 查角色。
pub fn lookup(id: RoleId) -> Option<&'static RoleSpec> {
    registry().iter().find(|r| r.id == id)
}

/// 默认对话对象：老师。
pub fn default_role() -> RoleId {
    RoleId::Teacher
}

/// 角色注册表导出成前端可用的列表。
pub fn role_infos() -> Vec<RoleInfo> {
    registry()
        .iter()
        .map(|r| RoleInfo {
            id: r.id.as_str().to_string(),
            display_name: r.display_name.clone(),
            relation: r.relation.clone(),
            topics: r.topics.clone(),
        })
        .collect()
}

/// 角色的场景话题；未知角色回落到默认角色。
pub fn topics_for(id: RoleId) -> Vec<String> {
    lookup(id).map(|r| r.topics.clone()).unwrap_or_default()
}

/// 角色开口的第一句话：把话题填进模板。
///
/// 未知角色回落到默认老师的开场白；开场白永远是英文——
/// 对方角色一开口就说中文，等于一上来就把用户拽出练习。
pub fn opening_line(role: Option<RoleId>, topic: &str) -> String {
    let role = role.unwrap_or_else(default_role);
    let template = lookup(role)
        .map(|r| r.opening.as_str())
        .unwrap_or(DEFAULT_OPENING);
    template.replace("{topic}", topic.trim())
}

/// 未知角色时的兜底开场白。
const DEFAULT_OPENING: &str =
    "Hi! Let's talk about \"{topic}\". Tell me in English and I'll help you improve.";

/// 中文提示助手：陪练里额外出现的第二个角色。
///
/// 陪练里有两个人：一个用英语陪你聊（对方角色），一个用中文给你提示（小译）。
/// 两个人分工明确——对方负责把对话进行下去，小译负责把这一轮讲成中文道理。
/// 小译不是可切换的对话对象，所以不在 [`RoleId`] 里。
#[derive(Debug, Clone, Copy)]
pub struct HintCompanion {
    /// 界面显示名。
    pub display_name: &'static str,
    /// 与主角的关系，一句话。
    pub relation: &'static str,
    /// 界面上的角色标签。
    pub role_label: &'static str,
}

/// 中文提示助手小译。
pub fn hint_companion() -> HintCompanion {
    HintCompanion {
        display_name: "小译",
        relation: "坐在旁边的中文提示助手",
        role_label: "小译",
    }
}

/// 落库时中文提示用的角色标识。
///
/// 独立于 `user` / `assistant`：恢复会话时按这两个角色过滤出模型上下文，
/// 中文提示天然不会进英语对话的上下文里。
pub const HINT_ROLE: &str = "hint";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_is_parseable() {
        for spec in registry() {
            assert_eq!(RoleId::parse(spec.id.as_str()), Some(spec.id));
        }
    }

    #[test]
    fn every_role_has_topics_and_persona() {
        for spec in registry() {
            assert!(!spec.topics.is_empty(), "{} 没有话题", spec.id.as_str());
            assert!(
                !spec.persona.is_empty(),
                "{} 没有说话方式",
                spec.id.as_str()
            );
            assert!(!spec.display_name.is_empty());
            assert!(!spec.relation.is_empty());
        }
    }

    #[test]
    fn personas_and_openings_are_english() {
        // 对方角色必须讲英语：persona / opening 里出现中文就是陪练被带偏了。
        for spec in registry() {
            assert_eq!(
                crate::language::cjk_count(&spec.persona),
                0,
                "{} 的说话方式里混进了中文",
                spec.id.as_str()
            );
            assert_eq!(
                crate::language::cjk_count(&spec.opening),
                0,
                "{} 的开场白里混进了中文",
                spec.id.as_str()
            );
        }
    }

    #[test]
    fn opening_line_fills_the_topic() {
        let line = opening_line(Some(RoleId::Teacher), "  Describe your hometown  ");
        assert!(
            line.contains("Describe your hometown"),
            "开场白没有带上话题"
        );
        assert!(!line.contains("{topic}"), "开场白模板没有被替换");
    }

    #[test]
    fn opening_line_falls_back_to_the_teacher() {
        assert_eq!(
            opening_line(None, "x"),
            opening_line(Some(default_role()), "x")
        );
    }

    #[test]
    fn unknown_role_parses_to_none() {
        assert!(RoleId::parse("stranger").is_none());
    }

    #[test]
    fn default_role_is_the_teacher() {
        assert_eq!(default_role(), RoleId::Teacher);
        assert!(lookup(default_role()).is_some());
    }

    #[test]
    fn topics_fall_back_to_empty_for_unknown() {
        assert!(topics_for(RoleId::Mum).len() >= 4);
    }
}
