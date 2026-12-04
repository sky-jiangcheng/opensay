//! 退避重试。
//!
//! 只重试 `ModelError::is_retryable()` 为真的错误（网络 / 超时 / 5xx / 429 / 打分格式），
//! 401、参数错误、响应缺字段一律立即失败——重试只会浪费额度。

use crate::client::OpenAiClient;
use crate::error::ModelError;
use opensay_core::{ModelEndpoint, Rubric, ScoreReport};
use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    /// 最多尝试次数（含首次）。
    pub max_attempts: u32,
    /// 首次退避基数，之后按 2 的幂递增。
    pub base_delay_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            max_attempts: 3,
            base_delay_ms: 150,
        }
    }
}

impl RetryPolicy {
    /// 第 `attempt` 次失败后的等待时间：base, 2×base, 4×base …（上限 64×）。
    pub fn delay_for(&self, attempt: u32) -> Duration {
        let factor = 1u64 << attempt.saturating_sub(1).min(6);
        Duration::from_millis(self.base_delay_ms.saturating_mul(factor))
    }
}

/// 带退避的评分调用。
pub async fn score_with_retry(
    client: &OpenAiClient,
    endpoint: &ModelEndpoint,
    api_key: Option<&str>,
    system: &str,
    user: &str,
    rubric: &Rubric,
    policy: RetryPolicy,
) -> Result<ScoreReport, ModelError> {
    let max_attempts = policy.max_attempts.max(1);
    let mut attempt = 0;

    loop {
        attempt += 1;
        match client
            .score(endpoint, api_key, system, user, rubric)
            .await
        {
            Ok(report) => return Ok(report),
            Err(e) => {
                if !e.is_retryable() || attempt >= max_attempts {
                    return Err(e);
                }
                tracing::warn!(attempt, error = %e, "模型调用失败，准备退避重试");
                tokio::time::sleep(policy.delay_for(attempt)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_grows_exponentially() {
        let p = RetryPolicy {
            max_attempts: 5,
            base_delay_ms: 100,
        };
        assert_eq!(p.delay_for(1), Duration::from_millis(100));
        assert_eq!(p.delay_for(2), Duration::from_millis(200));
        assert_eq!(p.delay_for(3), Duration::from_millis(400));
        assert_eq!(p.delay_for(10), Duration::from_millis(6400));
    }
}
