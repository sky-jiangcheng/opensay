//! eval 的集成测试：数据集解析、统计量、期望判定。

use opensay_core::Config;
use opensay_eval::{run, EvalOptions, FixtureScorer, GoldSet, Scorer, StubScorer};

fn goldset(json: &str) -> GoldSet {
    GoldSet::from_json(json).expect("金标集应能解析")
}

#[test]
fn parses_goldset() {
    let g = goldset(
        r#"{
          "version": "1.0.0",
          "cases": [
            {"id":"a","topic":"t","answer":"hello world"},
            {"id":"b","topic":"t","answer":"x","expect_total":80,"tolerance":5,"expect_verdict":"confirmed"}
          ]
        }"#,
    );
    assert_eq!(g.cases.len(), 2);
    assert_eq!(g.cases[0].tolerance, 5);
    assert_eq!(g.cases[1].expect_total, Some(80));
    assert_eq!(
        g.cases[1].expected_verdict(),
        Some(opensay_core::Verdict::Confirmed)
    );
}

#[test]
fn stub_is_deterministic_and_stable() {
    let g = goldset(
        r#"{"version":"1.0.0","cases":[{"id":"a","topic":"t","answer":"a reasonably long answer"}]}"#,
    );
    let opts = EvalOptions {
        repeat: 3,
        ..Default::default()
    };
    let report = run(&StubScorer, &g, &opts);

    assert_eq!(report.total_runs, 3);
    assert_eq!(report.cases[0].min, report.cases[0].max, "桩应每次同分");
    assert_eq!(report.cases[0].stddev, 0.0);
    assert!(report.stable);
    assert!(report.ok);
}

#[test]
fn fixture_variance_is_detected() {
    // 同一句话两次打分相差 30 分 → 方差应被识别
    // 夹具必须覆盖 rubric 的全部维度：总分按全量权重折算，缺维度会按 0 分计。
    let raw = r#"{
      "a": [
        "{\"dimensions\":[{\"name\":\"语法\",\"score\":60},{\"name\":\"用词地道性\",\"score\":60},{\"name\":\"句式多样性\",\"score\":60},{\"name\":\"连贯性\",\"score\":60}]}",
        "{\"dimensions\":[{\"name\":\"语法\",\"score\":90},{\"name\":\"用词地道性\",\"score\":90},{\"name\":\"句式多样性\",\"score\":90},{\"name\":\"连贯性\",\"score\":90}]}"
      ]
    }"#;
    let rubric = Config::default().correction.rubric;
    let scorer = FixtureScorer::from_json(rubric, raw).unwrap();

    let g = goldset(r#"{"version":"1.0.0","cases":[{"id":"a","topic":"t","answer":"x"}]}"#);
    let opts = EvalOptions {
        repeat: 2,
        stability_threshold: 5.0,
        ..Default::default()
    };
    let report = run(&scorer, &g, &opts);

    assert_eq!(report.cases[0].mean, 75.0);
    assert!((report.cases[0].stddev - 15.0).abs() < 1e-9);
    assert!(!report.stable, "标准差 15 > 阈值 5，应判不稳定");
    assert!(!report.ok);
}

#[test]
fn expectation_mismatch_fails() {
    let g = goldset(
        r#"{"version":"1.0.0","cases":[
             {"id":"a","topic":"t","answer":"x","expect_total":99,"tolerance":1}
           ]}"#,
    );
    let opts = EvalOptions {
        repeat: 2,
        stability_threshold: 50.0,
        ..Default::default()
    };
    let report = run(&StubScorer, &g, &opts);

    assert!(!report.cases[0].passed);
    assert!(report.cases[0].note.contains("偏离期望"));
    assert!(!report.ok);
}

#[test]
fn fixture_missing_case_is_reported_as_failure() {
    let scorer = FixtureScorer::from_json(Config::default().correction.rubric, "{}").unwrap();
    let g = goldset(r#"{"version":"1.0.0","cases":[{"id":"a","topic":"t","answer":"x"}]}"#);
    let report = run(&scorer, &g, &EvalOptions::default());

    assert!(!report.cases[0].passed);
    assert!(report.cases[0].note.contains("打分失败"));
}

#[test]
fn scorer_trait_is_object_safe() {
    // CLI 里用 Box<dyn Scorer>，这里确保 trait object 可用
    let scorer: Box<dyn Scorer> = Box::new(StubScorer);
    let case = opensay_eval::GoldCase {
        id: "a".into(),
        topic: "t".into(),
        answer: "x".into(),
        expect_total: None,
        tolerance: 5,
        expect_verdict: None,
    };
    let report = scorer.score(&case).unwrap();
    assert!(report.total >= 55 && report.total < 100);
}
