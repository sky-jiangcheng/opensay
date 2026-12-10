//! 集成测试：把配置、打分、状态机串起来跑一轮完整练习。

use opensay_core::{
    parse_report, Config, PracticeMachine, PracticeState, ScoreReport, Secret, Thresholds, Verdict,
};

/// examples/config.example.json 必须能被解析并通过校验。
#[test]
fn example_config_loads() {
    let raw = include_str!("../../examples/config.example.json");
    let cfg = Config::from_json(raw).expect("示例配置应通过校验");
    assert_eq!(cfg.app.language, opensay_core::Language::En);
    assert_eq!(cfg.correction.thresholds.confirm_score, 85);
    assert_eq!(cfg.correction.rubric.dimensions.len(), 4);

    let sum: f32 = cfg
        .correction
        .rubric
        .dimensions
        .iter()
        .map(|d| d.weight)
        .sum();
    assert!((sum - 1.0).abs() < 0.01);
}

/// 第三方模型示例配置必须能加载并通过校验。
#[test]
fn deepseek_example_config_loads() {
    let raw = include_str!("../../examples/config.deepseek.example.json");
    let cfg = Config::from_json(raw).expect("第三方模型示例应通过校验");
    let scoring = cfg.model.scoring_endpoint();
    assert_eq!(scoring.provider, Some(opensay_core::ProviderId::Deepseek));
    assert_eq!(scoring.base_url, "https://api.deepseek.com/v1");
    assert!(scoring.streaming);

    let chat = cfg.model.chat_endpoint();
    assert_eq!(chat.provider, Some(opensay_core::ProviderId::Deepseek));
    assert_eq!(chat.model_id, "deepseek-chat");
}

/// 配置 → 打分 → 状态机 的一次完整串联。
#[test]
fn full_practice_turn_with_config() {
    let raw = include_str!("../../examples/config.example.json");
    let cfg = Config::from_json(raw).unwrap();
    let rubric = &cfg.correction.rubric;
    let thresholds = cfg.correction.thresholds;

    let mut machine = PracticeMachine::new(thresholds);

    // 1. 用户提交一段表达。
    machine.submit_answer().unwrap();
    assert_eq!(machine.state(), PracticeState::AwaitingScore);

    // 2. 模型返回打分（含 markdown 代码块，模拟真实输出）。
    let llm_raw = r#"```json
    {"dimensions":[
      {"name":"语法","score":82,"comment":"冠词使用有误"},
      {"name":"用词地道性","score":78},
      {"name":"句式多样性","score":75},
      {"name":"连贯性","score":80}
    ]}
    ```"#;
    let report = parse_report(llm_raw, rubric).unwrap();
    assert_eq!(report.dimensions.len(), 4);

    // 3. 未达标 → 进入修改态。
    let t = machine.apply_score(report.clone()).unwrap().clone();
    assert_eq!(t.verdict, Some(Verdict::NeedsCorrection));
    assert_eq!(machine.state(), PracticeState::NeedsCorrection);

    // 4. 用户修改后重发，第二次达标。
    machine.submit_answer().unwrap();
    let better = ScoreReport {
        dimensions: vec![],
        total: 91,
        comments: vec![],
        ..Default::default()
    };
    let t = machine.apply_score(better).unwrap().clone();
    assert_eq!(t.verdict, Some(Verdict::AutoPassed));
    assert_eq!(machine.state(), PracticeState::TurnComplete);

    // 5. 下一轮复位。
    machine.next_turn().unwrap();
    assert_eq!(machine.state(), PracticeState::Idle);
}

/// 密钥：明文不进配置，导出给客户端的快照不含密钥。
#[test]
fn api_key_never_leaks() {
    let mut cfg = Config::default();
    cfg.model.api_key = Some(Secret::from_plaintext("sk-top-secret", "master"));

    let json = cfg.to_pretty_json().unwrap();
    assert!(!json.contains("sk-top-secret"), "配置不得包含明文密钥");

    let snapshot = cfg.to_client_snapshot().unwrap();
    assert!(!snapshot.contains("sk-top-secret"));
    assert!(!snapshot.contains("api_key"));
}

/// 阈值调整能改变判定结果。
#[test]
fn thresholds_drive_verdict() {
    let report = ScoreReport {
        dimensions: vec![],
        total: 88,
        comments: vec![],
        ..Default::default()
    };
    let strict = Thresholds {
        confirm_score: 90,
        auto_pass_score: 95,
        max_attempts: 3,
    };
    let lenient = Thresholds {
        confirm_score: 80,
        auto_pass_score: 90,
        max_attempts: 3,
    };
    assert_eq!(report.verdict(&strict), Verdict::NeedsCorrection);
    assert_eq!(report.verdict(&lenient), Verdict::Confirmed);
}

/// 四份 rubric 预设：权重合计为 1，英语预设与历史默认逐字一致。
#[test]
fn rubric_presets_are_well_formed() {
    use opensay_core::{Language, Rubric};

    let en = Rubric::for_language(Language::En);
    let default = Config::default().correction.rubric;
    assert_eq!(en, default, "英语预设必须与默认维度逐字一致");

    for language in [Language::En, Language::Ja, Language::De, Language::Es] {
        let rubric = Rubric::for_language(language);
        assert_eq!(
            rubric.dimensions.len(),
            4,
            "{} 应有四个维度",
            language.as_str()
        );
        let sum: f32 = rubric.dimensions.iter().map(|d| d.weight).sum();
        assert!(
            (sum - 1.0).abs() < 0.001,
            "{} 的权重合计是 {sum}",
            language.as_str()
        );
        assert!(rubric.is_builtin_preset(), "预设置自身都认不出来");
    }
}

/// examples/rubrics/*.json 与代码里的预设是一份事实：两边不许多一个维度、差一点权重。
#[test]
fn example_rubric_files_match_the_code() {
    use opensay_core::{Language, Rubric};

    let files = [
        (Language::En, include_str!("../../examples/rubrics/en.json")),
        (Language::Ja, include_str!("../../examples/rubrics/ja.json")),
        (Language::De, include_str!("../../examples/rubrics/de.json")),
        (Language::Es, include_str!("../../examples/rubrics/es.json")),
    ];
    for (language, raw) in files {
        let parsed: serde_json::Value = serde_json::from_str(raw).expect("预设文件应是合法 JSON");
        let rubric: Rubric = serde_json::from_value(parsed["rubric"].clone())
            .expect("预设文件里的 rubric 段应能解析");
        assert_eq!(
            rubric,
            Rubric::for_language(language),
            "{} 的示例文件与代码预设不一致",
            language.as_str()
        );
    }
}
