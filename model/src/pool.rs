//! 共享的阻塞 HTTP 客户端池。
//!
//! TTS 与 ASR 走 `reqwest::blocking`，且通常在 UI/命令线程上被同步调用。
//! 每次新建 `blocking::Client` 都会重建连接池与后台线程：既浪费，也让同一
//! 供应商的重复请求（连续朗读、识别）失去连接复用。
//!
//! 这里让进程内共享**同一个**客户端实例：底层连接池只建一次，超时由调用方
//! 按请求设置。`blocking::Client` 是 `Sync + Send` 且克隆即共享池，因此用
//! `Arc` 持有即可，无需加锁。

use std::sync::{Arc, OnceLock};

fn pool() -> &'static Arc<reqwest::blocking::Client> {
    static POOL: OnceLock<Arc<reqwest::blocking::Client>> = OnceLock::new();
    POOL.get_or_init(|| {
        Arc::new(
            reqwest::blocking::Client::builder()
                .build()
                .expect("构建共享 HTTP 客户端失败"),
        )
    })
}

/// 取进程内共享的阻塞客户端（克隆后仍共享同一连接池）。
pub fn pooled_blocking_client() -> Arc<reqwest::blocking::Client> {
    pool().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_is_shared_not_recreated() {
        // 两次获取返回的是同一个静态 Arc 实例的克隆，证明连接池只建一次。
        assert!(
            std::ptr::eq(pooled_blocking_client().as_ref(), pool().as_ref()),
            "两次调用应共享同一个底层客户端，而非各自新建"
        );
    }
}
