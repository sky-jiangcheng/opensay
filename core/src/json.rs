//! 从可能夹杂自然语言的输出里抠出 JSON。
//!
//! 免费模型经常不听话：正文里可能带「好的，这是评分：」这样的开场白、
//! 可能用 ```json 包一层、也可能把 JSON 截断在中间。逐个 case 处理很啰嗦，
//! 这里给一个统一的「找出第一个完整的 JSON 片段」的实现。

/// 找出 `raw` 里第一个完整的 JSON 对象或数组。
///
/// 返回的片段从 `{` / `[` 开始到与之配对的 `}` / `]` 结束。
/// 字符串字面量里的括号不参与配对。
pub fn extract_json(raw: &str) -> Option<&str> {
    let bytes = raw.as_bytes();
    let start = bytes.iter().position(|b| *b == b'{' || *b == b'[')?;
    let opener = bytes[start];
    let closer = if opener == b'{' { b'}' } else { b']' };

    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut escaped = false;

    for i in start..bytes.len() {
        let c = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if c == b'\\' {
                escaped = true;
            } else if c == b'"' {
                in_string = false;
            }
            continue;
        }
        match c {
            b'"' => in_string = true,
            _ if c == opener => depth += 1,
            _ if c == closer => {
                depth -= 1;
                if depth == 0 {
                    return Some(&raw[start..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_plain_object() {
        assert_eq!(extract_json(r#"{"a":1}"#), Some(r#"{"a":1}"#));
    }

    #[test]
    fn finds_object_inside_prose() {
        let raw =
            "好的，这是评分：\n{\"dimensions\":[{\"name\":\"语法\",\"score\":88}]}\n希望有帮助";
        assert_eq!(
            extract_json(raw),
            Some(r#"{"dimensions":[{"name":"语法","score":88}]}"#)
        );
    }

    #[test]
    fn finds_object_inside_code_fence() {
        let raw = "```json\n{\"a\":[1,2]}\n```";
        assert_eq!(extract_json(raw), Some(r#"{"a":[1,2]}"#));
    }

    #[test]
    fn ignores_braces_inside_strings() {
        let raw = r#"{"comment":"用 { 占位符，注意 } 配对","score":80}"#;
        assert_eq!(
            extract_json(raw),
            Some(r#"{"comment":"用 { 占位符，注意 } 配对","score":80}"#)
        );
    }

    #[test]
    fn finds_bare_array() {
        assert_eq!(extract_json("[1,2,3]"), Some("[1,2,3]"));
    }

    #[test]
    fn truncated_json_is_none() {
        assert_eq!(extract_json(r#"{"dimensions":[{"name":"语法""#), None);
    }

    #[test]
    fn no_json_is_none() {
        assert_eq!(extract_json("今天天气不错"), None);
    }
}
