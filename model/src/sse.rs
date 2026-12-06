//! SSE 增量解析。纯函数，便于用真实抓包片段做回归。
//!
//! OpenAI 兼容的流式响应形如：
//! ```text
//! data: {"choices":[{"delta":{"content":"Hello"}}]}
//!
//! data: [DONE]
//! ```

use serde_json::Value;

/// 从字节缓冲区里取出所有完整行，剩下不完整的留在 `buf` 里等下一块。
///
/// 按**字节**切分是必要的：UTF-8 字符可能跨 chunk 边界，逐块解码会把它劈成乱码。
/// 完整行一定是完整字符序列，跨边界的半个字符会留在缓冲区里等到下一块再拼。
pub fn drain_lines(buf: &mut Vec<u8>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
        let mut line: Vec<u8> = buf.drain(..=pos).collect();
        while line.last() == Some(&b'\n') || line.last() == Some(&b'\r') {
            line.pop();
        }
        lines.push(String::from_utf8_lossy(&line).into_owned());
    }
    lines
}

/// 是否为结束标记。
pub fn is_done(line: &str) -> bool {
    line.trim() == "data: [DONE]"
}

/// 取出流里的服务端错误帧。
///
/// 部分供应商在 SSE 中途用 `data: {"error": {...}}` 报错；不识别它的话，
/// 用户只会看到一段空回复，而错误信息被静默丢弃。
pub fn extract_error(line: &str) -> Option<String> {
    let data = line.strip_prefix("data:")?.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(data).ok()?;
    let err = value.get("error")?;
    let message = err
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| err.to_string());
    Some(message)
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
        let mut buf = Vec::from("data: a\ndata: b\ndata: par");
        let lines = drain_lines(&mut buf);
        assert_eq!(lines, vec!["data: a", "data: b"]);
        assert_eq!(buf, b"data: par");
    }

    #[test]
    fn keeps_multibyte_char_split_across_chunks() {
        // “好” 是 3 字节 UTF-8，被拆到两个 chunk 里：按字节累积才不会乱码。
        let raw = "data: {\"content\":\"好\"}\n";
        let bytes = raw.as_bytes();
        let split = bytes.iter().position(|b| *b == b'\xe5').unwrap() + 1;

        let mut buf: Vec<u8> = Vec::new();
        buf.extend_from_slice(&bytes[..split]);
        assert!(drain_lines(&mut buf).is_empty(), "半行不应产出结果");

        buf.extend_from_slice(&bytes[split..]);
        let lines = drain_lines(&mut buf);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains('好'), "实际: {}", lines[0]);
    }

    #[test]
    fn extracts_server_error_frame() {
        let line = r#"data: {"error":{"message":"model overloaded","code":503}}"#;
        assert_eq!(extract_error(line).as_deref(), Some("model overloaded"));
        assert_eq!(extract_error(r#"data: {"choices":[]}"#), None);
        assert_eq!(extract_error("data: [DONE]"), None);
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
        let mut buf = Vec::from(raw);
        let mut acc = String::new();
        for line in drain_lines(&mut buf) {
            if let Some(d) = extract_delta(&line) {
                acc.push_str(&d);
            }
        }
        assert_eq!(acc, "I see");
    }
}
