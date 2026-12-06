//! 命令行入口。
//!
//! ```text
//! opensay-eval --gold examples/goldset.example.json --repeat 3
//! opensay-eval --gold ... --stub                 # 无模型、无网络冒烟
//! opensay-eval --gold ... --fixture fx.json      # 固定回放，验证统计逻辑
//! opensay-eval --gold ... --config config.json --json-out report.json
//! ```

use opensay_core::{Config, ErrorPayload};
use opensay_eval::{run, EvalOptions, FixtureScorer, GoldSet, ModelScorer, Scorer, StubScorer};

struct Args {
    gold: String,
    config: Option<String>,
    repeat: usize,
    stability: f64,
    min_pass_rate: f64,
    stub: bool,
    fixture: Option<String>,
    json_out: Option<String>,
    markdown_out: Option<String>,
    help: bool,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            gold: "examples/goldset.example.json".to_string(),
            config: None,
            repeat: 3,
            stability: 5.0,
            min_pass_rate: 0.8,
            stub: false,
            fixture: None,
            json_out: None,
            markdown_out: None,
            help: false,
        }
    }
}

fn next_value<I: Iterator<Item = String>>(it: &mut I, flag: &str) -> Result<String, String> {
    it.next().ok_or_else(|| format!("{flag} 缺少取值"))
}

fn parse_args<I: Iterator<Item = String>>(mut it: I) -> Result<Args, String> {
    let mut args = Args::default();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--gold" => args.gold = next_value(&mut it, "--gold")?,
            "--config" => args.config = Some(next_value(&mut it, "--config")?),
            "--fixture" => args.fixture = Some(next_value(&mut it, "--fixture")?),
            "--json-out" => args.json_out = Some(next_value(&mut it, "--json-out")?),
            "--markdown-out" => args.markdown_out = Some(next_value(&mut it, "--markdown-out")?),
            "--repeat" => {
                args.repeat = next_value(&mut it, "--repeat")?
                    .parse()
                    .map_err(|_| "--repeat 必须是正整数".to_string())?
            }
            "--stability" => {
                args.stability = next_value(&mut it, "--stability")?
                    .parse()
                    .map_err(|_| "--stability 必须是数字".to_string())?
            }
            "--min-pass-rate" => {
                args.min_pass_rate = next_value(&mut it, "--min-pass-rate")?
                    .parse()
                    .map_err(|_| "--min-pass-rate 必须是 0~1 之间的小数".to_string())?
            }
            "--stub" => args.stub = true,
            "-h" | "--help" => args.help = true,
            other => return Err(format!("未知参数: {other}")),
        }
    }
    Ok(args)
}

const HELP: &str = "\
opensay-eval —— 金标集回归

用法:
  opensay-eval [选项]

选项:
  --gold <path>          金标集路径（默认 examples/goldset.example.json）
  --config <path>        配置文件；模型模式使用其中的 scoring 端点与 rubric
  --repeat <n>           每条用例重复打分次数（默认 3）
  --stability <f>        标准差上限，超过即判不稳定（默认 5.0）
  --min-pass-rate <f>    通过率下限（默认 0.8）
  --stub                 确定性桩，不需要模型与网络
  --fixture <path>       固定回放 JSON，用于验证统计逻辑
  --json-out <path>      额外输出 JSON 报告
  --markdown-out <path>  额外输出 Markdown 报告
  -h, --help             显示帮助
";

fn print_report(report: &opensay_eval::EvalReport) {
    println!(
        "金标回归 · {} 条用例 · {} 次打分",
        report.total_cases, report.total_runs
    );
    println!("{}", "─".repeat(78));
    println!(
        "{:<16} {:>6} {:>8} {:>10}  {:<16} 结果",
        "ID", "均值", "标准差", "区间", "判定(最近)"
    );
    for case in &report.cases {
        let verdict = case.verdicts.last().map(String::as_str).unwrap_or("-");
        println!(
            "{:<16} {:>6.1} {:>8.2} {:>10}  {:<16} {}",
            case.id,
            case.mean,
            case.stddev,
            format!("{}-{}", case.min, case.max),
            verdict,
            if case.passed { "✓" } else { "✗" }
        );
        if !case.passed {
            println!("{:>18}└─ {}", "", case.note);
        }
    }
    println!("{}", "─".repeat(78));
    println!(
        "通过率 {:.1}% · 最大标准差 {:.2} · 稳定性 {}",
        report.pass_rate * 100.0,
        report.max_stddev,
        if report.stable { "✓" } else { "✗" }
    );
    println!("结果：{}", if report.ok { "通过" } else { "未通过" });
}

fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("参数错误: {e}\n\n{HELP}");
            std::process::exit(2);
        }
    };

    if args.help {
        println!("{HELP}");
        return;
    }

    let gold = match GoldSet::load(&args.gold) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    let config = match &args.config {
        Some(path) => match Config::load(path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("加载配置失败: {e}");
                std::process::exit(2);
            }
        },
        None => Config::default(),
    };

    let opts = EvalOptions {
        repeat: args.repeat,
        stability_threshold: args.stability,
        min_pass_rate: args.min_pass_rate,
        thresholds: config.correction.thresholds,
    };

    let scorer: Box<dyn Scorer> = if args.stub {
        Box::new(StubScorer)
    } else if let Some(path) = &args.fixture {
        let raw = match std::fs::read_to_string(path) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("读取 fixture 失败: {e}");
                std::process::exit(2);
            }
        };
        match FixtureScorer::from_json(config.correction.rubric.clone(), &raw) {
            Ok(s) => Box::new(s),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
    } else {
        // 主密钥的读取顺序必须与其它入口一致：环境变量 → 系统钥匙串 → master.key 文件。
        // 只认环境变量会让正常安装（密钥在钥匙串里）的 eval 必然解不出 API Key，
        // 请求不带 Authorization 直接 401，而且错误还被 `.ok()` 吞掉。
        let master_key = opensay_core::load_master_key().unwrap_or_default();
        let api_key = config
            .model
            .api_key
            .as_ref()
            .and_then(|s| match s.expose(&master_key) {
                Ok(plain) => Some(plain),
                Err(e) => {
                    eprintln!("解密 API Key 失败（主密钥来源不一致？）: {e}");
                    None
                }
            });
        if api_key.is_none() && config.model.api_key.is_some() {
            eprintln!("提示：未能解密 API Key，请求将以未授权方式发出");
        }
        match ModelScorer::new(&config, api_key) {
            Ok(s) => Box::new(s),
            Err(e) => {
                eprintln!("初始化模型打分失败: {e}");
                std::process::exit(2);
            }
        }
    };

    let report = run(scorer.as_ref(), &gold, &opts);
    print_report(&report);

    // 报告写盘失败必须让 CI 判失败：否则「报告根本没生成」会被当成回归通过。
    let mut report_write_failed = false;

    if let Some(path) = &args.json_out {
        match serde_json::to_string_pretty(&report) {
            Ok(json) => {
                if let Err(e) = std::fs::write(path, json) {
                    eprintln!("写入 JSON 报告失败: {e}");
                    report_write_failed = true;
                }
            }
            Err(e) => {
                eprintln!("序列化报告失败: {e}");
                report_write_failed = true;
            }
        }
    }

    if let Some(path) = &args.markdown_out {
        if let Err(e) = std::fs::write(path, opensay_eval::to_markdown(&report)) {
            eprintln!("写入 Markdown 报告失败: {e}");
            report_write_failed = true;
        }
    }

    if report_write_failed {
        std::process::exit(2);
    }

    // 让 CI 能直接根据退出码判断
    if !report.ok {
        let payload: ErrorPayload =
            opensay_core::CoachError::Internal("金标回归未通过".to_string()).into();
        eprintln!("{}: {}", payload.code, payload.message);
        std::process::exit(1);
    }
}
