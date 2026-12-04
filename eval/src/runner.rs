//! 跑一轮金标回归。

use crate::dataset::{GoldCase, GoldSet};
use opensay_core::Thresholds;
use crate::report::{mean, stddev, CaseSummary, EvalReport};
use crate::scorer::Scorer;

#[derive(Debug, Clone, Copy)]
pub struct EvalOptions {
    /// 每条用例重复打分次数。
    pub repeat: usize,
    /// 标准差超过该值即视为「不稳定」。
    pub stability_threshold: f64,
    /// 通过率低于该值即视为回归。
    pub min_pass_rate: f64,
    /// 判定阈值，来自配置。
    pub thresholds: Thresholds,
}

impl Default for EvalOptions {
    fn default() -> Self {
        EvalOptions {
            repeat: 3,
            stability_threshold: 5.0,
            min_pass_rate: 0.8,
            thresholds: Thresholds::default(),
        }
    }
}

pub fn run<S: Scorer + ?Sized>(scorer: &S, gold: &GoldSet, opts: &EvalOptions) -> EvalReport {
    let repeat = opts.repeat.max(1);
    let mut cases = Vec::with_capacity(gold.cases.len());
    let mut total_runs = 0usize;

    for case in &gold.cases {
        let mut totals = Vec::with_capacity(repeat);
        let mut verdicts = Vec::with_capacity(repeat);
        let mut errors = Vec::new();

        for _ in 0..repeat {
            total_runs += 1;
            match scorer.score(case) {
                Ok(report) => {
                    totals.push(report.total);
                    verdicts.push(report.verdict(&opts.thresholds).as_str().to_string());
                }
                Err(e) => errors.push(e.to_string()),
            }
        }

        cases.push(summarize(case, &totals, &verdicts, &errors));
    }

    let passed = cases.iter().filter(|c| c.passed).count();
    let pass_rate = if cases.is_empty() {
        1.0
    } else {
        passed as f64 / cases.len() as f64
    };
    let max_stddev = cases
        .iter()
        .map(|c| c.stddev)
        .fold(0.0_f64, f64::max);
    let stable = max_stddev <= opts.stability_threshold;

    EvalReport {
        total_cases: cases.len(),
        total_runs,
        pass_rate,
        max_stddev,
        stable,
        ok: stable && pass_rate >= opts.min_pass_rate,
        cases,
    }
}

fn summarize(
    case: &GoldCase,
    totals: &[u8],
    verdicts: &[String],
    errors: &[String],
) -> CaseSummary {
    if !errors.is_empty() {
        return CaseSummary {
            id: case.id.clone(),
            runs: totals.len(),
            mean: mean(totals),
            stddev: stddev(totals),
            min: totals.iter().copied().min().unwrap_or(0),
            max: totals.iter().copied().max().unwrap_or(0),
            verdicts: verdicts.to_vec(),
            passed: false,
            note: format!("打分失败 {} 次：{}", errors.len(), errors[0]),
        };
    }

    let m = mean(totals);
    let mut note = String::new();
    let mut passed = true;

    if let Some(expected) = case.expect_total {
        let diff = (m - expected as f64).abs();
        if diff > case.tolerance as f64 {
            passed = false;
            note.push_str(&format!(
                "均分 {m:.1} 偏离期望 {expected}（容差 ±{}）",
                case.tolerance
            ));
        }
    }

    if let Some(expected) = case.expected_verdict() {
        let expected_str = expected.as_str();
        let hits = verdicts.iter().filter(|v| *v == expected_str).count();
        let majority = hits * 2 > verdicts.len();
        if !majority {
            passed = false;
            if !note.is_empty() {
                note.push_str("；");
            }
            note.push_str(&format!("判定不一致，期望 {expected_str}"));
        }
    }

    if note.is_empty() {
        note = "符合期望".to_string();
    }

    CaseSummary {
        id: case.id.clone(),
        runs: totals.len(),
        mean: m,
        stddev: stddev(totals),
        min: totals.iter().copied().min().unwrap_or(0),
        max: totals.iter().copied().max().unwrap_or(0),
        verdicts: verdicts.to_vec(),
        passed,
        note,
    }
}
