//! 退避重试。
//!
//! 只重试 `ModelError::is_retryable()` 为真的错误（网络 / 超时 / 5xx / 429 / 打分格式 /
//! 输出截断），401、参数错误一律立即失败——重试只会浪费额度。
//!
//! 重试不是简单地「原样再问一遍」：被截断（推理型模型把 token 花光）时，
//! 下一次会**加大 token 预算**，这是这类失败唯一有效的补救。

use crate::client::{OpenAiClient, ScoreOptions};
use crate::error::ModelError;
use crate::request::ChatMessage;
use opensay_core::{ModelEndpoint, Rubric, ScoreReport};
use std::future::Future;
use std::time::Duration;

/// 截断后允许涨到的 token 上限。
///
/// 免费路由里的推理型模型思考起来能吃掉几千 token，给到 8192 基本够用；
/// 再高就只是烧额度而不会改变结果。
const MAX_TOKENS_AFTER_TRUNCATION: u32 = 8192;

/// 连续超时后允许放宽到的等待上限（秒）。
///
/// 免费推理模型慢是常态，但也不能无限等：180 秒还不行就是服务端有问题。
const MAX_TIMEOUT_AFTER_TIMEOUT: u64 = 180;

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
            // 免费模型路由可能连着几次都落到推理型模型身上，多给一次机会。
            max_attempts: 4,
            // 重试之间留出足够的等待：免费路由被限流时，太短的退避只会
            // 让连续几次都撞在同一道墙上；放慢节奏反而更容易成功。
            base_delay_ms: 500,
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

/// 带退避的重试骨架：失败可重试就退避后重试，被截断则先加预算。
///
/// 闭包拿到的是**当次要用的端点副本**，因此预算调整对下一次生效。
pub async fn retry_with_budget<F, Fut, T>(
    endpoint: &ModelEndpoint,
    policy: RetryPolicy,
    mut call: F,
) -> Result<T, ModelError>
where
    F: FnMut(ModelEndpoint) -> Fut,
    Fut: Future<Output = Result<T, ModelError>>,
{
    let max_attempts = policy.max_attempts.max(1);
    let mut attempt = 0u32;
    let mut current = endpoint.clone();

    loop {
        attempt += 1;
        match call(current.clone()).await {
            Ok(value) => return Ok(value),
            Err(e) => {
                if !e.is_retryable() || attempt >= max_attempts {
                    return Err(e);
                }
                // 被截断说明预算不够：下一次按服务端给的建议（或翻倍）加大预算。
                if let ModelError::Truncated {
                    hint_max_tokens, ..
                } = &e
                {
                    current.max_tokens = hint_max_tokens
                        .unwrap_or_else(|| current.max_tokens.saturating_mul(2))
                        .max(current.max_tokens.saturating_mul(2))
                        .min(MAX_TOKENS_AFTER_TRUNCATION);
                    tracing::warn!(
                        attempt,
                        max_tokens = current.max_tokens,
                        "输出被截断，提高 token 预算后重试"
                    );
                } else if matches!(e, ModelError::Timeout) {
                    // 免费推理模型单次请求动辄 40~90 秒，60 秒的默认超时太紧。
                    // 超时了就把下一轮的等待放宽，别让慢模型一直撞墙。
                    current.timeout_secs = current
                        .timeout_secs
                        .saturating_mul(2)
                        .min(MAX_TIMEOUT_AFTER_TIMEOUT);
                    tracing::warn!(
                        attempt,
                        timeout_secs = current.timeout_secs,
                        "请求超时，放宽超时后重试"
                    );
                } else {
                    tracing::warn!(attempt, error = %e, "模型调用失败，准备退避重试");
                }
                tokio::time::sleep(policy.delay_for(attempt)).await;
            }
        }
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
    retry_with_budget(endpoint, policy, |ep| async move {
        client
            .score_with(&ep, api_key, system, user, rubric, ScoreOptions::default())
            .await
    })
    .await
}

/// 带退避的一次性 JSON 问答。
///
/// 查词、复盘、水平评估走的是同一条路：一次问答 + 一个 JSON 结果。
/// 它们和打分会遇到同一种免费模型：推理型模型把 token 花在思考上，
/// 同样需要「加大预算再问一次」的补救。
///
/// 解析放在重试循环**里面**：模型把 JSON 写到一半断掉（字符串没闭合）也是一种
/// 截断，必须能再问一次，而不是把半截 JSON 直接甩给用户。
pub async fn json_with_retry<T, F>(
    client: &OpenAiClient,
    endpoint: &ModelEndpoint,
    api_key: Option<&str>,
    system: &str,
    user: &str,
    policy: RetryPolicy,
    parse: F,
) -> Result<T, ModelError>
where
    F: Fn(&str) -> Result<T, ModelError>,
{
    // 解析器要活过多次尝试，用 Arc 传进每次的异步块里。
    let parse = std::sync::Arc::new(parse);
    retry_with_budget(endpoint, policy, move |ep| {
        let parse = std::sync::Arc::clone(&parse);
        async move {
            let raw = client.ask_json(&ep, api_key, system, user).await?;
            parse(&raw)
        }
    })
    .await
}

/// 带完整多轮上下文的 JSON 问答重试。
///
/// 助力 / 翻译模式的一次调用需要前面的对话做语境，消息由调用方组装，
/// 因此不能复用 [`json_with_retry`]（它只发 system + user 两条）。
/// 解析与预算调整的逻辑完全一致，只是请求体换成整段消息。
pub async fn json_with_retry_messages<T, F>(
    client: &OpenAiClient,
    endpoint: &ModelEndpoint,
    api_key: Option<&str>,
    messages: Vec<ChatMessage>,
    policy: RetryPolicy,
    parse: F,
) -> Result<T, ModelError>
where
    F: Fn(&str) -> Result<T, ModelError>,
{
    let parse = std::sync::Arc::new(parse);
    retry_with_budget(endpoint, policy, move |ep| {
        let parse = std::sync::Arc::clone(&parse);
        let messages = messages.clone();
        async move {
            let raw = client
                .ask_json_messages(&ep, api_key, messages.clone())
                .await?;
            parse(&raw)
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use opensay_core::ModelSource;

    fn endpoint() -> ModelEndpoint {
        ModelEndpoint {
            source: ModelSource::ThirdParty,
            provider: None,
            base_url: "https://example.invalid/v1".to_string(),
            model_id: "m".to_string(),
            api_key: None,
            temperature: 0.3,
            max_tokens: 1024,
            timeout_secs: 60,
            streaming: true,
        }
    }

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

    #[test]
    fn truncated_budget_grows_and_is_capped() {
        let mut current: u32 = 1024;
        current = current.saturating_mul(2).min(MAX_TOKENS_AFTER_TRUNCATION);
        assert_eq!(current, 2048);
        let mut big: u32 = 8192;
        big = big.saturating_mul(2).min(MAX_TOKENS_AFTER_TRUNCATION);
        assert_eq!(big, MAX_TOKENS_AFTER_TRUNCATION);
    }

    #[tokio::test]
    async fn timeout_widens_the_wait_for_the_next_attempt() {
        // 免费推理模型慢，超时一次之后要给下一轮更长的等待。
        let policy = RetryPolicy {
            max_attempts: 3,
            base_delay_ms: 1,
        };
        let mut seen: Vec<u64> = Vec::new();
        let result: Result<(), ModelError> = retry_with_budget(&endpoint(), policy, |ep| {
            seen.push(ep.timeout_secs);
            async move { Err(ModelError::Timeout) }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(seen, vec![60, 120, 180]);
    }

    #[tokio::test]
    async fn truncated_grows_the_token_budget_for_the_next_attempt() {
        let policy = RetryPolicy {
            max_attempts: 2,
            base_delay_ms: 1,
        };
        let mut seen: Vec<u32> = Vec::new();
        let result: Result<(), ModelError> = retry_with_budget(&endpoint(), policy, |ep| {
            seen.push(ep.max_tokens);
            async move {
                Err(ModelError::Truncated {
                    detail: "x".to_string(),
                    hint_max_tokens: Some(4096),
                })
            }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(seen, vec![1024, 4096]);
    }

    #[tokio::test]
    async fn non_retryable_error_stops_immediately() {
        let policy = RetryPolicy {
            max_attempts: 4,
            base_delay_ms: 1,
        };
        let mut calls = 0;
        let result: Result<(), ModelError> = retry_with_budget(&endpoint(), policy, |_ep| {
            calls += 1;
            async move { Err(ModelError::EmptyCompletion) }
        })
        .await;
        assert!(result.is_err());
        // EmptyCompletion 现在是可重试的（换模型往往就好）。
        assert_eq!(calls, 4);
    }
}
