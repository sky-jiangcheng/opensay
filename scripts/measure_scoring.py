#!/usr/bin/env python3
"""Phase 0 打分实测：对一组候选模型跑同一份金标集，产出一份对比报告。

用途：回答「本地小模型的打分方差能不能接受，还是必须打分走远端」。

用法：
    python3 scripts/measure_scoring.py --matrix examples/model-matrix.example.json --out out/
    python3 scripts/measure_scoring.py --stub --out out/          # 不接模型，验证流水线

产物：
    out/<model>.config.json    实际下发的配置
    out/<model>.report.json    opensay-eval 的 JSON 报告
    out/REPORT.md              对比与结论
"""

from __future__ import annotations

import argparse
import copy
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EVAL_DIR = ROOT / "eval"


def run_eval(out_dir: Path, name: str, gold: Path, cfg: Path | None, args) -> dict | None:
    report_path = out_dir / f"{name}.report.json"
    md_path = out_dir / f"{name}.report.md"

    cmd = [
        "cargo", "run", "--offline", "--quiet", "--",
        "--gold", str(gold),
        "--repeat", str(args.repeat),
        "--stability", str(args.stability),
        "--min-pass-rate", str(args.min_pass_rate),
        "--json-out", str(report_path),
        "--markdown-out", str(md_path),
    ]
    if cfg is not None:
        cmd += ["--config", str(cfg)]
    else:
        cmd.append("--stub")

    print(f"  → {name} ...", flush=True)
    proc = subprocess.run(cmd, cwd=EVAL_DIR, capture_output=True, text=True)
    if proc.returncode not in (0, 1):
        print(proc.stderr.strip()[:800])
        return None
    if not report_path.exists():
        return None
    return json.loads(report_path.read_text(encoding="utf-8"))


def write_report(out_dir: Path, results: list[tuple[str, dict]], args) -> Path:
    lines: list[str] = []
    lines.append("# Phase 0 · 打分稳定性实测\n")
    lines.append(f"- 金标集：`{args.gold}`")
    lines.append(f"- 每条用例重复：{args.repeat} 次")
    lines.append(f"- 稳定性阈值（标准差）：{args.stability}")
    lines.append(f"- 通过率下限：{args.min_pass_rate:.0%}\n")

    lines.append("## 汇总\n")
    lines.append("| 模型 | 用例 | 通过率 | 最大标准差 | 稳定性 | 结论 |")
    lines.append("|---|---|---|---|---|---|")
    stable_candidates: list[tuple[str, dict]] = []
    for name, report in results:
        ok = report["ok"]
        stable = report["stable"]
        if stable and report["pass_rate"] >= args.min_pass_rate:
            stable_candidates.append((name, report))
        lines.append(
            f"| {name} | {report['total_cases']} | {report['pass_rate'] * 100:.1f}% "
            f"| {report['max_stddev']:.2f} | {'✓' if stable else '✗'} "
            f"| {'通过' if ok else '未通过'} |"
        )

    lines.append("\n## 明细\n")
    for name, report in results:
        lines.append(f"### {name}\n")
        lines.append("| 用例 | 均值 | 标准差 | 区间 | 判定 | 结果 |")
        lines.append("|---|---|---|---|---|---|")
        for case in report["cases"]:
            verdict = case["verdicts"][-1] if case["verdicts"] else "-"
            lines.append(
                f"| {case['id']} | {case['mean']:.1f} | {case['stddev']:.2f} "
                f"| {case['min']}-{case['max']} | {verdict} | {'✓' if case['passed'] else '✗'} |"
            )
        lines.append("")

    lines.append("## 结论\n")
    if not results:
        lines.append("没有任何模型跑出报告，请检查端点或参数。")
    elif stable_candidates:
        best = min(stable_candidates, key=lambda kv: kv[1]["max_stddev"])
        lines.append(
            f"✅ 有 {len(stable_candidates)} 个模型同时满足「稳定」与「通过率」要求。"
            f"其中打分方差最小的是 **{best[0]}**（标准差 {best[1]['max_stddev']:.2f}）。"
        )
        lines.append("\n建议：打分优先用该模型；若它是本地模型，可以走「本地打分 + 远端对话」的混合配置。")
    else:
        lines.append(
            "❌ 没有模型同时满足稳定性与通过率要求。"
            "建议把打分切到远端更强的模型（`model` 用远端，`model.chat` 可用本地）。"
        )

    path = out_dir / "REPORT.md"
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def main() -> int:
    parser = argparse.ArgumentParser(description="Phase 0 打分稳定性实测")
    parser.add_argument("--matrix", default="examples/model-matrix.example.json")
    parser.add_argument("--out", default="out")
    parser.add_argument("--stub", action="store_true", help="不接真实模型，跑桩验证流水线")
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("--stability", type=float, default=5.0)
    parser.add_argument("--min-pass-rate", type=float, default=0.8)
    parser.add_argument("--gold", default=None, help="覆盖 matrix 里的金标集路径")
    args = parser.parse_args()

    out_dir = ROOT / args.out
    out_dir.mkdir(parents=True, exist_ok=True)

    matrix_path = (ROOT / args.matrix).resolve()
    matrix = json.loads(matrix_path.read_text(encoding="utf-8"))
    gold = Path(args.gold).resolve() if args.gold else (ROOT / matrix["gold"]).resolve()
    args.gold = str(gold)

    if args.stub:
        print("桩模式：验证流水线，不代表真实模型表现")
        report = run_eval(out_dir, "stub-baseline", gold, None, args)
        results = [("stub-baseline", report)] if report else []
    else:
        base = json.loads((ROOT / matrix["base_config"]).read_text(encoding="utf-8"))
        results = []
        for model in matrix["models"]:
            cfg = copy.deepcopy(base)
            cfg["model"].update(
                {
                    "source": model["source"],
                    "provider": model["provider"],
                    "base_url": model["base_url"],
                    "model_id": model["model_id"],
                    "temperature": model.get("temperature", 0.3),
                }
            )
            if model.get("api_key_cipher"):
                cfg["model"]["api_key"] = model["api_key_cipher"]

            cfg_path = out_dir / f"{model['name']}.config.json"
            cfg_path.write_text(json.dumps(cfg, ensure_ascii=False, indent=2), encoding="utf-8")

            report = run_eval(out_dir, model["name"], gold, cfg_path, args)
            if report:
                results.append((model["name"], report))

    report_path = write_report(out_dir, results, args)
    print(f"\n报告已写入 {report_path}")

    # 有任一模型通过则视为整体可接受
    return 0 if any(r["ok"] for _, r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
