//! 对话角色注册表：主角女孩生活圈里会遇到的人。
//!
//! 每个角色是「关系 + 场景 + 说话方式」的组合：
//! - **关系**决定语气——妈妈唠叨、爸爸稳重、老师严谨、同学活泼、鹦鹉天真；
//! - **场景**决定默认话题——同一段话，跟不同的人聊的东西本来就不一样；
//! - **说话方式**进 system prompt，让同一个模型演出不同的人。
//!
//! 主角阿叩（Kou）是**用户本人**，只出现在用户这一侧，不作为对话对象。
//! 对话对象默认是老师格瑞；可以在界面上随时换人，换人后立刻换一套话题与语气。
//!
//! 两条语言约定：
//! - `display_name` / `relation` 是**界面文案**，跟随界面语言（当前中文）；
//! - `persona` / `opening` / `topics` 是**角色说的话**，跟随目标语言——
//!   陪练要练的是目标语言，对方角色说别的语言，这一轮就白练了。
//!
//! 内容按语言拆到子模块：`en` / `ja` / `de` / `es`；`RoleId` 与中文界面身份各只有一份。

use crate::config::Language;
use serde::{Deserialize, Serialize};

mod de;
mod en;
mod es;
mod ja;

/// 可选的对话对象。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleId {
    /// 格瑞：口语老师，负责纠错与示范。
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
    /// 全部角色，按界面展示顺序。
    pub const ALL: [RoleId; 5] = [
        RoleId::Teacher,
        RoleId::Classmate,
        RoleId::Mum,
        RoleId::Dad,
        RoleId::Friend,
    ];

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

/// 下发给前端的只读视图。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleInfo {
    pub id: String,
    pub display_name: String,
    pub relation: String,
    pub topics: Vec<String>,
}

/// 一个角色在某种目标语言下的内容。
///
/// `persona` 进 system prompt，`opening` 是角色开口的第一句，`topics` 是练习入口；
/// 三者都是角色「自己说」的话，所以按目标语言各写一份。
pub(super) struct Content {
    pub persona: &'static str,
    pub topics: &'static [&'static str],
    pub opening: &'static str,
}

/// 角色在某种目标语言下的内容；口音变体归一到基础语言。
fn content(language: Language, id: RoleId) -> Content {
    match language.base() {
        Language::Ja => ja::content(id),
        Language::De => de::content(id),
        Language::Es => es::content(id),
        _ => en::content(id),
    }
}

/// 角色的中文界面身份（显示名、关系）。目标语言不影响这两项。
fn identity(id: RoleId) -> (&'static str, &'static str) {
    match id {
        RoleId::Teacher => ("格瑞老师", "陪你练口语的老师，严谨但护着你"),
        RoleId::Classmate => ("小卡", "同桌，最爱和你八卦"),
        RoleId::Mum => ("妈妈", "总在催你早睡的那个"),
        RoleId::Dad => ("爸爸", "带你运动、带你修东西的那个"),
        RoleId::Friend => ("噗噜", "养在窗台上的小鹦鹉"),
    }
}

/// 默认对话对象：老师。
pub fn default_role() -> RoleId {
    RoleId::Teacher
}

/// 角色在目标语言下的说话方式，进 system prompt。
pub fn persona_for(language: Language, id: RoleId) -> &'static str {
    content(language, id).persona
}

/// 角色注册表导出成前端可用的列表；话题跟随目标语言。
pub fn role_infos(language: Language) -> Vec<RoleInfo> {
    RoleId::ALL
        .iter()
        .map(|&id| {
            let (display_name, relation) = identity(id);
            RoleInfo {
                id: id.as_str().to_string(),
                display_name: display_name.to_string(),
                relation: relation.to_string(),
                topics: content(language, id)
                    .topics
                    .iter()
                    .map(|t| t.to_string())
                    .collect(),
            }
        })
        .collect()
}

/// 角色开口的第一句话：把话题填进模板。
///
/// 开场白永远说目标语言——对方角色一开口就说别的语言，等于一上来就把用户拽出练习。
pub fn opening_line(role: Option<RoleId>, language: Language, topic: &str) -> String {
    let role = role.unwrap_or_else(default_role);
    content(language, role)
        .opening
        .replace("{topic}", topic.trim())
}

/// 中文提示助手：陪练里额外出现的第二个角色。
///
/// 陪练里有两个人：一个用目标语言陪你聊（对方角色），一个用母语给你提示（小译）。
/// 两个人分工明确——对方负责把对话进行下去，小译负责把这一轮讲成母语道理。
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
/// 中文提示天然不会进对话的上下文里。
pub const HINT_ROLE: &str = "hint";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_is_parseable() {
        for id in RoleId::ALL {
            assert_eq!(RoleId::parse(id.as_str()), Some(id));
        }
    }

    #[test]
    fn every_role_has_content_in_every_language() {
        for language in [
            Language::En,
            Language::EnUs,
            Language::EnGb,
            Language::Ja,
            Language::De,
            Language::Es,
        ] {
            for id in RoleId::ALL {
                let role = content(language, id);
                assert!(!role.persona.is_empty(), "{} 没有说话方式", id.as_str());
                assert_eq!(role.topics.len(), 5, "{} 话题数不对", id.as_str());
                assert!(
                    role.topics.iter().all(|t| !t.trim().is_empty()),
                    "{} 有空话题",
                    id.as_str()
                );
                assert!(
                    role.opening.contains("{topic}"),
                    "{} 的开场白丢了话题占位",
                    id.as_str()
                );
                let (display_name, relation) = identity(id);
                assert!(!display_name.is_empty());
                assert!(!relation.is_empty());
            }
        }
    }

    #[test]
    fn content_uses_the_target_language() {
        // 角色说的话必须是目标语言：英语/德语/西语里没有中日韩字符，
        // 日语里必须有假名——只有汉字的话跟中文分不开。
        for id in RoleId::ALL {
            for language in [Language::En, Language::De, Language::Es] {
                let role = content(language, id);
                assert_eq!(
                    crate::language::cjk_count(role.persona),
                    0,
                    "{} 的 {} 说话方式里混进了中日韩字符",
                    id.as_str(),
                    language.as_str()
                );
                assert_eq!(
                    crate::language::cjk_count(role.opening),
                    0,
                    "{} 的 {} 开场白里混进了中日韩字符",
                    id.as_str(),
                    language.as_str()
                );
                for topic in role.topics {
                    assert_eq!(
                        crate::language::cjk_count(topic),
                        0,
                        "{} 的 {} 话题里混进了中日韩字符",
                        id.as_str(),
                        language.as_str()
                    );
                }
            }

            let ja = content(Language::Ja, id);
            assert!(
                crate::language::kana_count(ja.persona) > 0,
                "{} 的日语说话方式里没有假名",
                id.as_str()
            );
            assert!(
                crate::language::kana_count(ja.opening) > 0,
                "{} 的日语开场白里没有假名",
                id.as_str()
            );
        }
    }

    #[test]
    fn opening_line_fills_the_topic() {
        let line = opening_line(
            Some(RoleId::Teacher),
            Language::En,
            "  Describe your hometown  ",
        );
        assert!(
            line.contains("Describe your hometown"),
            "开场白没有带上话题"
        );
        assert!(!line.contains("{topic}"), "开场白模板没有被替换");
    }

    #[test]
    fn opening_line_follows_the_target_language() {
        let en = opening_line(Some(RoleId::Mum), Language::En, "x");
        let ja = opening_line(Some(RoleId::Mum), Language::Ja, "x");
        assert_ne!(en, ja, "开场白没跟着目标语言换");
        assert!(crate::language::kana_count(&ja) > 0, "日语开场白没有假名");
    }

    #[test]
    fn opening_line_falls_back_to_the_teacher() {
        for language in [Language::En, Language::Ja] {
            assert_eq!(
                opening_line(None, language, "x"),
                opening_line(Some(default_role()), language, "x")
            );
        }
    }

    #[test]
    fn role_infos_follow_the_language() {
        let en = role_infos(Language::En);
        let ja = role_infos(Language::Ja);
        assert_eq!(en.len(), RoleId::ALL.len());
        assert_eq!(
            en[0].display_name, ja[0].display_name,
            "界面身份不随目标语言变"
        );
        assert_ne!(en[0].topics, ja[0].topics, "话题应跟随目标语言");
    }

    #[test]
    fn unknown_role_parses_to_none() {
        assert!(RoleId::parse("stranger").is_none());
    }

    #[test]
    fn default_role_is_the_teacher() {
        assert_eq!(default_role(), RoleId::Teacher);
    }
}
