# Phase 0 · 打分稳定性实测

> **简体中文** · [English](PHASE0-MEASUREMENT.en.md)

> 目的：在写界面之前，先回答一个决定架构的问题——**本地小模型的打分方差，能不能撑起产品**。
> 如果答案是否，那么 `model`（打分）就应该指向远端，只有 `model.chat` 用本地。

## 为什么必须先测

一轮练习的判定完全依赖打分。如果同一个句子两次打分相差 10 分以上：

- 用户会遇到「刚才 86 过了，重说一遍变 82」；
- 阈值（85 / 90）失去意义；
- 错题本会把正常句子误判成问题句。

这类问题在 UI 上无法补救，只能在选型阶段解决。

## 三个指标

| 指标 | 含义 | 采集方式 |
|---|---|---|
| **标准差** | 同一句重复打分的波动 | `--repeat` 多次，报告里的 `stddev` |
| **通过率** | 与金标期望的一致程度 | 报告里的 `pass_rate` |
| **判定一致性** | 多数判定是否与期望一致 | 报告里的 `verdicts` 分布 |

## 决策标准

| 结果 | 结论 |
|---|---|
| 标准差 ≤ 3 且 通过率 ≥ 90% | ✅ 本地可用，直接定本地打分 |
| 3 < 标准差 ≤ 5 且 通过率 ≥ 80% | ⚠️ 本地可用，但必须固定 `temperature ≤ 0.3` + few-shot 示例 |
| 标准差 > 5 或 通过率 < 80% | ❌ 打分切远端；本地只做对话 |

> 这里刻意把「稳定」和「准」分开：一个模型可能每次都打 70（稳定但不准），也可能平均 85 但忽高忽低（准但不稳）。**两者都要过线**。

## 操作步骤

```bash
# 1. 确认本地 Ollama 在跑，且已拉取模型
ollama list

# 2. 按需改 examples/model-matrix.example.json 里的候选模型
#    （远端模型把 api_key_cipher 填上，主密钥放 OPENSAY_MASTER_KEY）

# 3. 跑实测
python3 scripts/measure_scoring.py \
  --matrix examples/model-matrix.example.json \
  --out out/phase0

# 4. 看结论
cat out/phase0/REPORT.md
```

先验证流水线本身是否通（不接模型）：

```bash
python3 scripts/measure_scoring.py --stub --out out/smoke
```

## 报告模板

实测完成后，把数字填进下面这张表，作为选型决策的记录：

| 候选 | 标准差 | 通过率 | 稳定性 | 结论 |
|---|---|---|---|---|
| qwen2.5:7b（本地） | | | | |
| qwen2.5:14b（本地） | | | | |
| deepseek-chat（远端） | | | | |

**最终配置结论**：打分用 `______`，对话用 `______`。

## 如果本地不达标，怎么配

打分与对话各有一个端点，配置里**只改字段、不改代码**。用 `provider` 预设更省事：

```jsonc
"model": {
  "provider": "deepseek",            // 打分：准优先
  "model_id": "deepseek-chat",
  "api_key": "<cipher>",
  "chat": {
    "provider": "ollama",            // 对话：省成本
    "model_id": "qwen2.5:7b",
    "temperature": 0.7
  }
}
```

也可以显式指定端点（不用预设）：

```jsonc
"model": {
  "source": "third-party",
  "base_url": "https://api.deepseek.com/v1",
  "model_id": "deepseek-chat",
  "api_key": "<cipher>",
  "chat": {
    "source": "local",
    "base_url": "http://127.0.0.1:11434/v1",
    "model_id": "qwen2.5:7b",
    "temperature": 0.7
  }
}
```

这条路径不需要改代码，只改配置。
