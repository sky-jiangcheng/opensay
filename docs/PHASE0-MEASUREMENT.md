# Phase 0 · Scoring Stability Measurement

> **English** · [简体中文](PHASE0-MEASUREMENT.zh-CN.md)

> Purpose: before writing the UI, answer one architecture-deciding question — **can the scoring variance of a small local model support the product?**
> If the answer is no, then `model` (scoring) should point to a remote endpoint, and only `model.chat` should use the local model.

## Why Measure First

The verdict of one practice turn depends entirely on scoring. If the same sentence scores more than 10 points apart on two attempts:

- users will encounter "it passed with 86 a moment ago, and now it's 82 when I say it again";
- the thresholds (85 / 90) lose their meaning;
- the mistakes notebook mistakenly flags normal sentences as problem sentences.

Problems of this kind cannot be remedied in the UI; they can only be solved at the model-selection stage.

## Three Metrics

| Metric | Meaning | Collection method |
|---|---|---|
| **Standard deviation** | The fluctuation of repeated scoring of the same sentence | `--repeat` multiple times; `stddev` in the report |
| **Pass rate** | The degree of agreement with gold-set expectations | `pass_rate` in the report |
| **Verdict consistency** | Whether the majority verdict agrees with expectations | `verdicts` distribution in the report |

## Decision Criteria

| Result | Conclusion |
|---|---|
| standard deviation ≤ 3 and pass rate ≥ 90% | ✅ Usable locally; go with local scoring |
| 3 < standard deviation ≤ 5 and pass rate ≥ 80% | ⚠️ Usable locally, but must fix `temperature ≤ 0.3` + few-shot examples |
| standard deviation > 5 or pass rate < 80% | ❌ Switch scoring to remote; local handles chat only |

> "Stable" and "accurate" are deliberately separated here: a model may score 70 every time (stable but inaccurate), or average 85 but fluctuate (accurate but unstable). **Both must clear the bar**.

## Procedure

```bash
# 1. Confirm local Ollama is running and the models are pulled
ollama list

# 2. Edit the candidate models in examples/model-matrix.example.json as needed
#    (fill api_key_cipher for remote models; put the master key in OPENSAY_MASTER_KEY)

# 3. Run the measurement
python3 scripts/measure_scoring.py \
  --matrix examples/model-matrix.example.json \
  --out out/phase0

# 4. Read the conclusion
cat out/phase0/REPORT.md
```

First verify that the pipeline itself works (without a model):

```bash
python3 scripts/measure_scoring.py --stub --out out/smoke
```

## Report Template

After the measurement, fill the numbers into the table below as the record of the model-selection decision:

| Candidate | Standard deviation | Pass rate | Stability | Conclusion |
|---|---|---|---|---|
| qwen2.5:7b (local) | | | | |
| qwen2.5:14b (local) | | | | |
| deepseek-chat (remote) | | | | |

**Final config decision**: scoring uses `______`, chat uses `______`.

## If Local Doesn't Meet the Bar, How to Configure

Scoring and chat each have an endpoint; in config you **only change fields, not code**. Using a `provider` preset is less work:

```jsonc
"model": {
  "provider": "deepseek",            // scoring: accuracy first
  "model_id": "deepseek-chat",
  "api_key": "<cipher>",
  "chat": {
    "provider": "ollama",            // chat: save cost
    "model_id": "qwen2.5:7b",
    "temperature": 0.7
  }
}
```

You can also specify endpoints explicitly (without presets):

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

This path requires no code changes — only config.
