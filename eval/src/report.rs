//! 报告结构与统计量。

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct CaseSummary {
    pub id: String,
    pub runs: usize,
    pub mean: f64,
    pub stddev: f64,
    pub min: u8,
    pub max: u8,
    pub verdicts: Vec<String>,
    pub passed: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub total_cases: usize,
    pub total_runs: usize,
    pub pass_rate: f64,
    pub max_stddev: f64,
    pub stable: bool,
    pub ok: bool,
    pub cases: Vec<CaseSummary>,
}

pub fn mean(xs: &[u8]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().map(|x| *x as f64).sum::<f64>() / xs.len() as f64
}

/// 总体标准差（除以 n）。
pub fn stddev(xs: &[u8]) -> f64 {
    if xs.len() <= 1 {
        return 0.0;
    }
    let m = mean(xs);
    let var = xs
        .iter()
        .map(|x| {
            let d = *x as f64 - m;
            d * d
        })
        .sum::<f64>()
        / xs.len() as f64;
    var.sqrt()
}

/// 渲染成 Markdown，便于直接贴进报告或 PR。
pub fn to_markdown(report: &EvalReport) -> String {
    let mut out = String::new();
    out.push_str("## 金标回归报告\n\n");
    out.push_str(&format!("- 用例数：{}\n", report.total_cases));
    out.push_str(&format!("- 打分次数：{}\n", report.total_runs));
    out.push_str(&format!("- 通过率：{:.1}%\n", report.pass_rate * 100.0));
    out.push_str(&format!("- 最大标准差：{:.2}\n", report.max_stddev));
    out.push_str(&format!(
        "- 稳定性：{}\n",
        if report.stable { "通过" } else { "不稳定" }
    ));
    out.push_str(&format!(
        "- 结论：**{}**\n\n",
        if report.ok { "通过" } else { "未通过" }
    ));
    out.push_str("| ID | 均值 | 标准差 | 区间 | 判定 | 结果 |\n");
    out.push_str("|---|---|---|---|---|---|\n");
    for case in &report.cases {
        out.push_str(&format!(
            "| {} | {:.1} | {:.2} | {}-{} | {} | {} |\n",
            case.id,
            case.mean,
            case.stddev,
            case.min,
            case.max,
            case.verdicts
                .last()
                .cloned()
                .unwrap_or_else(|| "-".to_string()),
            if case.passed { "✓" } else { "✗" }
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_and_stddev() {
        let xs = [80u8, 90, 100];
        assert!((mean(&xs) - 90.0).abs() < 1e-9);
        // 方差 = ((−10)^2 + 0 + 10^2)/3 = 66.67 → 标准差 ≈ 8.16
        assert!((stddev(&xs) - 8.164_965_8).abs() < 1e-6);
    }

    #[test]
    fn markdown_has_table_and_conclusion() {
        let report = EvalReport {
            total_cases: 1,
            total_runs: 2,
            pass_rate: 1.0,
            max_stddev: 0.0,
            stable: true,
            ok: true,
            cases: vec![CaseSummary {
                id: "a".to_string(),
                runs: 2,
                mean: 85.0,
                stddev: 0.0,
                min: 85,
                max: 85,
                verdicts: vec!["confirmed".to_string()],
                passed: true,
                note: "符合期望".to_string(),
            }],
        };
        let md = to_markdown(&report);
        assert!(md.contains("| ID |"));
        assert!(md.contains("**通过**"));
        assert!(md.contains("| a | 85.0 |"));
    }

    #[test]
    fn single_sample_has_zero_spread() {
        assert_eq!(stddev(&[77]), 0.0);
        assert_eq!(stddev(&[]), 0.0);
    }
}
