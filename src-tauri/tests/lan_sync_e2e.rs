//! 局域网同步端到端测试：真实监听端口 + 真实 TCP 请求。
//!
//! 覆盖设置页依赖的完整流程：健康检查、配对码校验、只读快照、密钥剥离、
//! 运行期配置热更新，以及重复启动/停止的行为。

use opensay_core::{Config, Secret};
use opensay_lib::lan_server::LanServer;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Harness {
    server: LanServer,
    shared: Arc<Mutex<Config>>,
    port: u16,
    code: String,
}

impl Harness {
    fn new(config: Config) -> Self {
        let shared = Arc::new(Mutex::new(config));
        let server = LanServer::default();
        let status = server.start(Arc::clone(&shared)).expect("服务应启动");
        let url = status.url.clone().expect("应返回地址");
        let port = url
            .rsplit(':')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("地址应包含端口");
        let code = status.code.clone().expect("应返回配对码");
        Harness {
            server,
            shared,
            port,
            code,
        }
    }

    fn get(&self, target: &str) -> Response {
        http_request(self.port, "GET", target)
    }

    fn snapshot(&self) -> Response {
        self.get(&format!("/snapshot?code={}", self.code))
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.server.stop();
    }
}

#[derive(Debug)]
struct Response {
    status: u16,
    body: String,
}

fn http_request(port: u16, method: &str, target: &str) -> Response {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("应能连接本机服务");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("设置读超时");
    write!(
        stream,
        "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .expect("写请求");

    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("读响应");
    let status = raw
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse().ok())
        .expect("响应应包含状态码");
    let body = raw
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    Response { status, body }
}

#[test]
fn health_is_public_and_read_only() {
    let harness = Harness::new(Config::default());
    let response = harness.get("/health");
    assert_eq!(response.status, 200, "健康检查不需要配对码");
    assert!(response.body.contains("\"ok\":true"));
    assert!(response.body.contains("\"mode\":\"read-only\""));
}

#[test]
fn snapshot_rejects_missing_or_wrong_pairing_code() {
    let harness = Harness::new(Config::default());

    assert_eq!(harness.get("/snapshot").status, 401, "缺少配对码应拒绝");

    let wrong = if harness.code == "000000" {
        "111111"
    } else {
        "000000"
    };
    let denied = harness.get(&format!("/snapshot?code={wrong}"));
    assert_eq!(denied.status, 401, "错误配对码应拒绝");

    assert_eq!(harness.snapshot().status, 200, "正确配对码应放行");
}

#[test]
fn snapshot_returns_config_without_any_secret() {
    let mut config = Config::default();
    config.app.name = "OpenSay-E2E".to_string();
    config.model.api_key = Some(Secret::from_ciphertext("model-cipher"));
    config.asr.api_key = Some(Secret::from_ciphertext("asr-cipher"));

    let harness = Harness::new(config);
    let response = harness.snapshot();
    assert_eq!(response.status, 200);
    assert!(response.body.contains("OpenSay-E2E"), "应返回只读配置");
    assert!(!response.body.contains("model-cipher"), "模型密钥必须剥离");
    assert!(!response.body.contains("asr-cipher"), "识别密钥必须剥离");
    assert!(
        !response.body.contains("\"api_key\""),
        "快照中不应出现任何 api_key 字段"
    );
}

#[test]
fn snapshot_follows_runtime_config_changes() {
    let harness = Harness::new(Config::default());
    let before = harness.snapshot();
    assert_eq!(before.status, 200);
    assert!(!before.body.contains("Live-Updated"));

    harness.shared.lock().expect("配置锁").app.name = "Live-Updated".to_string();

    let after = harness.snapshot();
    assert_eq!(after.status, 200);
    assert!(
        after.body.contains("Live-Updated"),
        "保存配置后无需重启，快照应读到新值"
    );
}

#[test]
fn unknown_route_and_non_get_are_rejected() {
    let harness = Harness::new(Config::default());
    assert_eq!(harness.get("/nope").status, 404);

    let response = http_request(harness.port, "POST", "/health");
    assert_eq!(response.status, 405, "只读服务不接受写方法");
}

#[test]
fn start_is_idempotent_and_stop_closes_listener() {
    let shared = Arc::new(Mutex::new(Config::default()));
    let server = LanServer::default();

    let first = server.start(Arc::clone(&shared)).expect("首次启动");
    let second = server.start(Arc::clone(&shared)).expect("重复启动应幂等");
    assert!(first.running && second.running);
    assert_eq!(first.url, second.url, "重复启动不应换端口");
    assert_eq!(first.code, second.code, "重复启动不应换配对码");

    let port: u16 = first
        .url
        .expect("应返回地址")
        .rsplit(':')
        .next()
        .and_then(|port| port.parse().ok())
        .expect("地址应包含端口");
    assert_eq!(http_request(port, "GET", "/health").status, 200);

    let stopped = server.stop().expect("应能停止");
    assert!(!stopped.running);
    assert!(!server.status().running);
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "停止后端口应关闭"
    );
}
