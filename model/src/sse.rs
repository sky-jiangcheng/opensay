//! SSE 增量解析。纯函数，便于用真实抓包片段做回归。
//!
//! OpenAI 兼容的流式响应形如：
//! ```text
//! data: {"choices":[{"delta":{"content":"Hello"}}]}
//!
//! data: [DONE]
//! ```

use serde_json::Value;

/// 从缓冲区里取出所有完整行，剩下不完整的留在 `buf` 里等下一块。
pub fn drain_lines(buf: &mut String) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(pos) = buf.find('\n') {
        let mut line: String = buf.drain(..=pos).collect();
        while line.ends_with('\n') || line.ends_with('\r') {
            line.pop();
        }
        lines.push(line);
    }
    lines
}

/// 是否为结束标记。
pub fn is_done(line: &str) -> bool {
    line.trim() == "data: [DONE]"
}

/// 取出一条 SSE 行里的增量文本。非 data 行、心跳、结束标记都返回 `None`。
pub fn extract_delta(line: &str) -> Option<String> {
    let data = line.strip_prefix("data:")?.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(data).ok()?;
    value
        .get("choices")?
        .get(0)?
        .get("delta")?
        .get("content")?
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drains_complete_lines_only() {
        let mut buf = String::from("data: a\ndata: b\ndata: par");
        let lines = drain_lines(&mut buf);
        assert_eq!(lines, vec!["data: a", "data: b"]);
        assert_eq!(buf, "data: par");
    }

    #[test]
    fn extracts_delta() {
        let line = r#"data: {"choices":[{"delta":{"content":"Hello"}}]}"#;
        assert_eq!(extract_delta(line).as_deref(), Some("Hello"));
    }

    #[test]
    fn ignores_done_and_heartbeat() {
        assert_eq!(extract_delta("data: [DONE]"), None);
        assert_eq!(extract_delta(": ping"), None);
        assert_eq!(extract_delta(""), None);
        assert!(is_done("data: [DONE]"));
        assert!(is_done("  data: [DONE]  "));
    }

    #[test]
    fn ignores_malformed_json() {
        assert_eq!(extract_delta("data: {not json}"), None);
        assert_eq!(extract_delta(r#"data: {"choices":[]}"#), None);
    }

    #[test]
    fn full_stream_reassembles() {
        let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"I \"}}]}\n\
                   data: {\"choices\":[{\"delta\":{\"content\":\"see\"}}]}\n\
                   data: [DONE]\n";
        let mut buf = String::from(raw);
        let mut acc = String::new();
        for line in drain_lines(&mut buf) {
            if let Some(d) = extract_delta(&line) {
                acc.push_str(&d);
            }
        }
        assert_eq!(acc, "I see");
    }
}
