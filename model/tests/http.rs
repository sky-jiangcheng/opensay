//! 用一个本地假 HTTP 服务验证真实请求链路，不依赖外网。

use opensay_core::Config;
use opensay_core::{AsrTranscriber, TtsSynthesizer};
use opensay_model::{ChatMessage, HttpAsrEngine, ModelError, OpenAiClient};
use std::io::{Read, Write};
use std::net::TcpListener;

/// 起一个只响应一次的极简 HTTP 服务，返回它的 base_url。
fn spawn_once(status: u16, body: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 16384];
            let _ = stream.read(&mut buf);
            let reason = if status == 200 { "OK" } else { "Error" };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\n\
                 Content-Type: application/json\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn score_roundtrip_against_fake_server() {
    let inner = r#"{"dimensions":[{"name":"语法","score":80},{"name":"用词地道性","score":90}]}"#;
    let envelope = serde_json::json!({
        "choices": [ { "message": { "role": "assistant", "content": inner } } ]
    })
    .to_string();
    let base = spawn_once(200, envelope);

    let cfg = Config::default();
    let mut endpoint = cfg.model.scoring_endpoint();
    endpoint.base_url = base;
    endpoint.timeout_secs = 5;

    let client = OpenAiClient::new().unwrap();
    let report = client
        .score(&endpoint, None, "system", "user", &cfg.correction.rubric)
        .await
        .expect("打分应成功");

    assert_eq!(report.dimensions.len(), 2);
    // 总分按 rubric 全量权重折算，模型没回的维度按 0 分计入：
    // (0.3×80 + 0.3×90 + 0.2×0 + 0.2×0) / 1.0 = 51。
    // 旧实现按「已返回维度的权重」归一化，会得到 85——那正是「少答一维就放行」的漏洞。
    assert_eq!(report.total, 51);
}

#[tokio::test]
async fn unauthorized_maps_to_http_error() {
    let base = spawn_once(401, "{\"error\":\"bad key\"}".to_string());

    let cfg = Config::default();
    let mut endpoint = cfg.model.scoring_endpoint();
    endpoint.base_url = base;
    endpoint.timeout_secs = 5;

    let client = OpenAiClient::new().unwrap();
    let err = client
        .score(&endpoint, Some("sk-bad"), "s", "u", &cfg.correction.rubric)
        .await
        .expect_err("401 应当失败");

    match err {
        ModelError::Http { status, .. } => {
            assert_eq!(status, 401);
            assert!(!ModelError::Http {
                status,
                body: String::new()
            }
            .is_retryable());
        }
        other => panic!("期望 Http 错误，实际 {other:?}"),
    }
}

#[tokio::test]
async fn malformed_model_output_is_scoring_error() {
    let envelope = serde_json::json!({
        "choices": [ { "message": { "content": "这不是 JSON" } } ]
    })
    .to_string();
    let base = spawn_once(200, envelope);

    let cfg = Config::default();
    let mut endpoint = cfg.model.scoring_endpoint();
    endpoint.base_url = base;
    endpoint.timeout_secs = 5;

    let client = OpenAiClient::new().unwrap();
    let err = client
        .score(&endpoint, None, "s", "u", &cfg.correction.rubric)
        .await
        .expect_err("非 JSON 应失败");

    assert!(matches!(err, ModelError::Scoring(_)));
}

/// 顺序响应多次请求的假服务，用于验证重试。
fn spawn_sequence(responses: Vec<(u16, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for (status, body) in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0u8; 16384];
            let _ = stream.read(&mut buf);
            let reason = if status == 200 { "OK" } else { "Error" };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\n\
                 Content-Type: application/json\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://{addr}")
}

fn ok_envelope() -> String {
    // 四个维度齐全，与 rubric 一致：总分 87。
    let inner = r#"{"dimensions":[{"name":"语法","score":80},{"name":"用词地道性","score":90},{"name":"句式多样性","score":85},{"name":"连贯性","score":92}]}"#;
    serde_json::json!({
        "choices": [ { "message": { "role": "assistant", "content": inner } } ]
    })
    .to_string()
}

#[tokio::test]
async fn retries_retryable_error_then_succeeds() {
    // 第一次 503，第二次 200
    let base = spawn_sequence(vec![(503, "busy".to_string()), (200, ok_envelope())]);

    let cfg = Config::default();
    let mut endpoint = cfg.model.scoring_endpoint();
    endpoint.base_url = base;
    endpoint.timeout_secs = 5;

    let client = OpenAiClient::new().unwrap();
    let report = opensay_model::score_with_retry(
        &client,
        &endpoint,
        None,
        "s",
        "u",
        &cfg.correction.rubric,
        opensay_model::RetryPolicy {
            max_attempts: 3,
            base_delay_ms: 1,
        },
    )
    .await
    .expect("第二次应成功");

    // 四维齐全：(0.3×80 + 0.3×90 + 0.2×85 + 0.2×92) / 1.0 = 86.4 → 86
    assert_eq!(report.total, 86);
}

#[tokio::test]
async fn does_not_retry_client_error() {
    // 401 不可重试：第二次响应给 200 也不该被用到
    let base = spawn_sequence(vec![(401, "bad key".to_string()), (200, ok_envelope())]);

    let cfg = Config::default();
    let mut endpoint = cfg.model.scoring_endpoint();
    endpoint.base_url = base;
    endpoint.timeout_secs = 5;

    let client = OpenAiClient::new().unwrap();
    let err = opensay_model::score_with_retry(
        &client,
        &endpoint,
        Some("sk-bad"),
        "s",
        "u",
        &cfg.correction.rubric,
        opensay_model::RetryPolicy {
            max_attempts: 3,
            base_delay_ms: 1,
        },
    )
    .await
    .expect_err("401 应立即失败");

    assert!(matches!(err, ModelError::Http { status: 401, .. }));
}

#[tokio::test]
async fn chat_stream_falls_back_when_provider_is_non_streaming() {
    // 非流式供应商：应退化为一次普通请求，并把整段文本回调一次
    let inner = "Hello there";
    let envelope = serde_json::json!({
        "choices": [ { "message": { "role": "assistant", "content": inner } } ]
    })
    .to_string();
    let base = spawn_once(200, envelope);

    let cfg = Config::default();
    let mut endpoint = cfg.model.chat_endpoint();
    endpoint.base_url = base;
    endpoint.model_id = "some-non-stream-model".to_string();
    endpoint.streaming = false;
    endpoint.timeout_secs = 5;

    let client = OpenAiClient::new().unwrap();
    let mut collected: Vec<String> = Vec::new();
    let full = client
        .chat_stream(&endpoint, None, vec![ChatMessage::user("hi")], |delta| {
            collected.push(delta.to_string())
        })
        .await
        .expect("非流式回退应成功");

    assert_eq!(full, "Hello there");
    assert_eq!(collected, vec!["Hello there".to_string()]);
}

/// 响应任意字节体的假服务。
fn spawn_once_bytes(status: u16, body: &[u8]) -> String {
    let body = body.to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 16384];
            let _ = stream.read(&mut buf);
            let reason = if status == 200 { "OK" } else { "Error" };
            let head = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    format!("http://{addr}")
}

fn tts_endpoint(base: &str) -> opensay_core::ModelEndpoint {
    let mut ep = opensay_core::Config::default().model.chat_endpoint();
    ep.base_url = base.to_string();
    ep.provider = Some(opensay_core::ProviderId::OpenAi);
    ep.timeout_secs = 5;
    ep
}

#[test]
fn http_tts_engine_returns_audio_bytes() {
    let audio = [0xff, 0xfb, 0x90, 0x00, 0x01, 0x02];
    let base = spawn_once_bytes(200, &audio);

    let engine =
        opensay_model::HttpTtsEngine::new(&tts_endpoint(&base), None, None).expect("引擎应能构造");
    let request = opensay_core::TtsRequest {
        text: "Hello there".to_string(),
        voice: None,
        lang: Some("en-US".to_string()),
        rate: 1.0,
        pitch: 1.0,
    };

    let bytes = engine.synthesize(&request).expect("合成应成功");
    assert_eq!(bytes, audio);
}

#[test]
fn http_tts_engine_reports_http_error() {
    let base = spawn_once_bytes(401, b"bad key");
    let engine = opensay_model::HttpTtsEngine::new(&tts_endpoint(&base), None, None).unwrap();
    let request = opensay_core::TtsRequest::new("hi");

    let err = engine.synthesize(&request).unwrap_err();
    match err {
        opensay_core::TtsError::Audio(msg) => assert!(msg.contains("401"), "实际: {msg}"),
        other => panic!("期望 Audio 错误，实际 {other:?}"),
    }
}

#[test]
fn http_asr_engine_transcribes_against_fake_server() {
    let body = r#"{"text":"My hometown is a small city.","confidence":0.91}"#.to_string();
    let base = spawn_once(200, body);

    let engine = HttpAsrEngine::new(&base, "whisper-1", None, 5).expect("引擎应能构造");
    let audio = [0x01u8, 0x02, 0x03];
    let result = engine.transcribe(&audio, Some("en")).expect("识别应成功");

    assert_eq!(result.text, "My hometown is a small city.");
    assert_eq!(result.confidence, Some(0.91));
    assert_eq!(result.engine, "http");
}

#[test]
fn http_asr_engine_reports_http_error() {
    let base = spawn_once(500, "upstream failure".to_string());
    let engine = HttpAsrEngine::new(&base, "whisper-1", None, 5).unwrap();

    let err = engine.transcribe(&[0x01], Some("en")).unwrap_err();
    match err {
        opensay_core::AsrError::Audio(msg) => assert!(msg.contains("500"), "实际: {msg}"),
        other => panic!("期望 Audio 错误，实际 {other:?}"),
    }
}

#[test]
fn http_asr_engine_rejects_empty_audio() {
    let base = spawn_once(200, r#"{"text":""}"#.to_string());
    let engine = HttpAsrEngine::new(&base, "whisper-1", None, 5).unwrap();
    assert!(matches!(
        engine.transcribe(&[], None),
        Err(opensay_core::AsrError::EmptyAudio)
    ));
}
