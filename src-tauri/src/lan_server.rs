//! Phase 3：局域网只读配置服务。
//!
//! 设计约束：
//! - 默认不启动，必须由用户在设置里手动开启；
//! - 只返回 `Config::to_client_snapshot()`（已剥离全部密钥），不提供写接口；
//! - 必须同时满足「来源是私有地址」和「配对码正确」才返回配置；
//! - 不引入额外依赖，直接用 `std::net` 起一个最小 HTTP/1.1 服务。
//!
//! 给 iOS 的用法：`GET http://<局域网地址>:<端口>/snapshot?code=<配对码>`。

use opensay_core::Config;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// 局域网服务状态，直接回给前端。
#[derive(Debug, Clone, serde::Serialize)]
pub struct LanStatus {
    pub running: bool,
    /// 已启动时给出可访问的地址（不含路径）。
    pub url: Option<String>,
    /// 本次启动生成的 6 位配对码。
    pub code: Option<String>,
}

impl LanStatus {
    fn stopped() -> Self {
        LanStatus {
            running: false,
            url: None,
            code: None,
        }
    }
}

struct Running {
    port: u16,
    code: String,
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// 局域网只读服务句柄，作为 Tauri 托管状态的一部分。
#[derive(Default)]
pub struct LanServer {
    inner: Mutex<Option<Running>>,
}

impl LanServer {
    /// 启动服务；已启动时直接返回当前状态（幂等）。
    pub fn start(&self, config: Arc<Mutex<Config>>) -> Result<LanStatus, String> {
        let mut slot = self.inner.lock().map_err(|e| format!("状态锁异常: {e}"))?;
        if let Some(running) = slot.as_ref() {
            return Ok(status_of(Some(running)));
        }

        let listener =
            TcpListener::bind(("0.0.0.0", 0)).map_err(|e| format!("无法监听局域网端口: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("设置非阻塞监听失败: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("读取监听地址失败: {e}"))?
            .port();
        let code = opensay_core::pairing_code();
        let stop = Arc::new(AtomicBool::new(false));

        let stop_thread = Arc::clone(&stop);
        let code_thread = code.clone();
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let code = code_thread.clone();
                        let config = Arc::clone(&config);
                        thread::spawn(move || handle_connection(stream, peer, &code, &config));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(120));
                    }
                    Err(_) => break,
                }
            }
        });

        let running = Running {
            port,
            code,
            stop,
            handle,
        };
        let status = status_of(Some(&running));
        *slot = Some(running);
        Ok(status)
    }

    /// 停止服务；未启动时返回未启动状态。
    pub fn stop(&self) -> Result<LanStatus, String> {
        let mut slot = self.inner.lock().map_err(|e| format!("状态锁异常: {e}"))?;
        if let Some(running) = slot.take() {
            running.stop.store(true, Ordering::Relaxed);
            let _ = running.handle.join();
        }
        Ok(LanStatus::stopped())
    }

    /// 查询当前状态。
    pub fn status(&self) -> LanStatus {
        match self.inner.lock() {
            Ok(slot) => status_of(slot.as_ref()),
            Err(_) => LanStatus::stopped(),
        }
    }
}

fn status_of(running: Option<&Running>) -> LanStatus {
    match running {
        Some(running) => LanStatus {
            running: true,
            url: Some(format!("http://{}:{}", local_ip(), running.port)),
            code: Some(running.code.clone()),
        },
        None => LanStatus::stopped(),
    }
}

/// 通过 UDP「连」一个公网地址拿到本机出口 IP；不实际发包。
fn local_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("8.8.8.8:80")?;
            socket.local_addr()
        })
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string())
}

/// 只接受私有地址：回环、10/8、172.16/12、192.168/16、链路本地与 IPv6 ULA。
fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn code_matches(query: &str, code: &str) -> bool {
    query.split('&').any(|pair| {
        pair.split_once('=')
            .map(|(key, value)| key == "code" && value == code)
            .unwrap_or(false)
    })
}

fn handle_connection(
    mut stream: TcpStream,
    peer: SocketAddr,
    code: &str,
    config: &Arc<Mutex<Config>>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    if !is_private(peer.ip()) {
        respond(
            &mut stream,
            403,
            "Forbidden",
            r#"{"error":"仅允许局域网访问"}"#,
        );
        return;
    }

    let mut buf = [0u8; 4096];
    let read = match stream.read(&mut buf) {
        Ok(0) | Err(_) => return,
        Ok(n) => n,
    };
    let request = String::from_utf8_lossy(&buf[..read]);
    let mut parts = request.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    if method != "GET" {
        respond(
            &mut stream,
            405,
            "Method Not Allowed",
            r#"{"error":"只支持 GET"}"#,
        );
        return;
    }

    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match path {
        "/health" => respond(
            &mut stream,
            200,
            "OK",
            r#"{"ok":true,"app":"opensay","mode":"read-only"}"#,
        ),
        "/snapshot" => {
            if !code_matches(query, code) {
                respond(
                    &mut stream,
                    401,
                    "Unauthorized",
                    r#"{"error":"配对码无效"}"#,
                );
                return;
            }
            let snapshot = config
                .lock()
                .ok()
                .and_then(|cfg| cfg.to_client_snapshot().ok());
            match snapshot {
                Some(body) => respond(&mut stream, 200, "OK", &body),
                None => respond(
                    &mut stream,
                    500,
                    "Internal Server Error",
                    r#"{"error":"配置快照生成失败"}"#,
                ),
            }
        }
        _ => respond(
            &mut stream,
            404,
            "Not Found",
            r#"{"error":"未知路径，可用：/health、/snapshot?code=..."}"#,
        ),
    }
}

fn respond(stream: &mut TcpStream, status: u16, reason: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_private_addresses_pass() {
        assert!(is_private("127.0.0.1".parse().unwrap()));
        assert!(is_private("192.168.1.20".parse().unwrap()));
        assert!(is_private("10.0.0.5".parse().unwrap()));
        assert!(is_private("172.16.3.4".parse().unwrap()));
        assert!(is_private("fe80::1".parse().unwrap()));
        assert!(is_private("fd00::1".parse().unwrap()));
        assert!(!is_private("8.8.8.8".parse().unwrap()));
        assert!(!is_private("2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn pairing_code_must_match_exactly() {
        assert!(code_matches("code=123456", "123456"));
        assert!(code_matches("foo=1&code=123456&bar=2", "123456"));
        assert!(!code_matches("code=123456", "654321"));
        assert!(!code_matches("", "123456"));
        assert!(!code_matches("code=", "123456"));
    }

    #[test]
    fn snapshot_requires_code_and_strips_secrets() {
        let mut config = Config::default();
        config.model.api_key = Some(opensay_core::Secret::from_ciphertext("deadbeef"));
        let shared = Arc::new(Mutex::new(config));

        let server = LanServer::default();
        let status = server.start(Arc::clone(&shared)).expect("服务应能启动");
        let url = status.url.clone().expect("应返回地址");
        let port: u16 = url.rsplit(':').next().unwrap().parse().expect("端口");
        let code = status.code.clone().expect("应返回配对码");

        let wrong = if code == "000000" { "111111" } else { "000000" };
        let denied = http_get(port, &format!("/snapshot?code={wrong}"));
        assert!(denied.starts_with("HTTP/1.1 401"), "{denied}");

        let allowed = http_get(port, &format!("/snapshot?code={code}"));
        assert!(allowed.starts_with("HTTP/1.1 200"), "{allowed}");
        assert!(!allowed.contains("deadbeef"), "快照必须剥离密钥");
        assert!(allowed.contains("\"asr\""), "快照应包含识别配置");

        server.stop().expect("服务应能停止");
    }

    fn http_get(port: u16, target: &str) -> String {
        use std::io::{Read, Write};

        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("连接本机服务");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("设置超时");
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
        )
        .expect("写请求");
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("读响应");
        response
    }
}
