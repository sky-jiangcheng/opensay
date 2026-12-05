//! 斜杠命令面板：候选过滤与选择状态。

use crate::command::{CommandSpec, COMMANDS};

/// 输入以 `/` 开头且尚未输入空格时，返回匹配的命令（前缀匹配）。
pub fn candidates(input: &str) -> Vec<&'static CommandSpec> {
    if input.contains('\n') {
        return Vec::new();
    }
    let query = input.trim();
    if !query.starts_with('/') || query.contains(char::is_whitespace) {
        return Vec::new();
    }
    COMMANDS
        .iter()
        .filter(|spec| spec.name.starts_with(query))
        .collect()
}

pub struct Palette {
    pub index: usize,
}

impl Palette {
    pub fn new() -> Self {
        Palette { index: 0 }
    }

    pub fn reset(&mut self) {
        self.index = 0;
    }

    pub fn clamp(&mut self, len: usize) {
        if len == 0 {
            self.index = 0;
        } else if self.index >= len {
            self.index = len - 1;
        }
    }

    pub fn up(&mut self, len: usize) {
        if len == 0 {
            self.index = 0;
        } else {
            self.index = (self.index + len - 1) % len;
        }
    }

    pub fn down(&mut self, len: usize) {
        if len == 0 {
            self.index = 0;
        } else {
            self.index = (self.index + 1) % len;
        }
    }

    pub fn selected<'a>(&self, list: &[&'a CommandSpec]) -> Option<&'a CommandSpec> {
        list.get(self.index).copied()
    }
}

/// Tab 补全：有参数的命令补一个空格，无参数命令直接补全名称。
/// 返回 (补全后的文本, 是否可以直接执行)。
pub fn completion(spec: &CommandSpec) -> (String, bool) {
    if spec.takes_args {
        (format!("{} ", spec.name), false)
    } else {
        (spec.name.to_string(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_by_prefix_and_closes_after_space() {
        let all = candidates("/");
        assert_eq!(all.len(), COMMANDS.len());
        let helps = candidates("/he");
        assert_eq!(helps.len(), 1);
        assert_eq!(helps[0].name, "/help");
        assert!(candidates("/topic hello").is_empty());
        assert!(candidates("/help\nmore").is_empty());
        assert!(candidates("hello").is_empty());
    }

    #[test]
    fn completion_adds_space_only_when_needed() {
        let help = COMMANDS.iter().find(|s| s.name == "/help").unwrap();
        assert_eq!(completion(help), ("/help".to_string(), true));
        let topic = COMMANDS.iter().find(|s| s.name == "/topic").unwrap();
        assert_eq!(completion(topic), ("/topic ".to_string(), false));
    }

    #[test]
    fn selection_wraps() {
        let mut p = Palette::new();
        p.up(3);
        assert_eq!(p.index, 2);
        p.down(3);
        assert_eq!(p.index, 0);
        p.clamp(0);
        assert_eq!(p.index, 0);
    }
}
