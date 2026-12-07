# 多语种 rubric 预设（英 / 日 / 德 / 西）

> 结论：rubric 不能靠翻译。雅思四维换到日语会漏掉敬语与文体，换到德语会漏掉格与性，换到西语会漏掉虚拟式。
> 这里给四份**可直接替换 `correction` 段**的预设，权重合计均为 1.0，阈值暂统一为 85 / 90 / 3。

## 1. 预设文件

| 语言 | 文件 | 参照 | 说明 |
| :--- | :--- | :--- | :--- |
| 英语 | `examples/rubrics/en.json` | IELTS 口语 | 与当前默认 rubric 逐字一致，用于零回归对照 |
| 日语 | `examples/rubrics/ja.json` | JLPT 语言知识 + 口语自建 | **JLPT 不设口语科目**，本预设不是官方口语标准 |
| 德语 | `examples/rubrics/de.json` | TestDaF / Goethe 口语要求 | 参考任务完成度、表达丰富度、语言正确性，非官方评分细则 |
| 西语 | `examples/rubrics/es.json` | DELE 口语 | 参考流利度、正确性、词汇、连贯 |

文件结构与配置里的 `correction` 段一致，可直接整段替换：

```json
{
  "rubric": { "dimensions": [{ "name": "语法与助词", "weight": 0.25 }] },
  "thresholds": { "confirm_score": 85, "auto_pass_score": 90, "max_attempts": 3 }
}
```

## 2. 四套维度

### 英语（保持现状）

| 维度 | 权重 | 考察点 |
| :--- | :--- | :--- |
| 语法 | 0.30 | 时态、主谓一致、冠词、介词、句子结构 |
| 用词地道性 | 0.30 | 搭配、语域、近义词选择 |
| 句式多样性 | 0.20 | 简单句 / 复合句 / 从句的变换 |
| 连贯性 | 0.20 | 连接词、指代、信息推进 |

文本评分不评发音，因此没有采用 IELTS 的四项原始划分。

### 日语

| 维度 | 权重 | 考察点 |
| :--- | :--- | :--- |
| 语法与助词 | 0.25 | 助词选择（は/が/を/に/で）、活用、时体态 |
| 敬语与文体 | 0.25 | です・ます体与普通体是否一致；尊敬語 / 謙譲語 / 丁寧語；内外关系 |
| 用词与搭配 | 0.25 | 词汇选择、コロケーション、和语词与汉语词的混用 |
| 连贯与自然度 | 0.25 | 接续词、指示词、会话推进、省略是否自然 |

日语最容易出现「语法全对但听起来不像日语」：助词和敬语各占 0.25，就是为了把这类问题显性化。

### 德语

| 维度 | 权重 | 考察点 |
| :--- | :--- | :--- |
| 语法：格与性 | 0.25 | Kasus（主/宾/与/属）、Genus、Numerus、形容词变格 |
| 语序与从句 | 0.20 | 主句动词第二位、从句动词末位、框型结构（Satzklammer） |
| 用词与语域 | 0.30 | 词汇选择、Sie / du、正式度、固定搭配 |
| 连贯性 | 0.25 | 连接词、代词指代、信息推进 |

德语权重最高的是「用词与语域」而不是语法：格与性错了通常仍能听懂，语域错了会直接冒犯对方。

### 西班牙语

| 维度 | 权重 | 考察点 |
| :--- | :--- | :--- |
| 动词变位与式 | 0.30 | 现在时 / 过去时 / 未完成时、虚拟式、人称一致 |
| ser/estar 与介词 | 0.20 | ser / estar、por / para、介词搭配 |
| 用词与语域 | 0.25 | 词汇、tú / usted、地区差异 |
| 连贯性 | 0.25 | 连接词、指代、叙事推进 |

虚拟式单列在「动词变位与式」里，不另开维度：对中级学习者来说，虚拟式错误和变位错误是同一类问题。

## 3. 分档：统一标尺 + 语言特异门槛

0-69 / 70-84 / 85-89 / 90-100 四档保持不变，保证跨语言可比。各语言「90 分以上必须体现」的内容不同：

| 语言 | 90 分以上必须体现 |
| :--- | :--- |
| en | 地道搭配 + 句式变化 + 连贯 |
| ja | 助词准确 + 文体一致 + 敬语得当 + 省略自然 |
| de | 格与性正确 + 动词位置正确 + 语域一致 |
| es | 变位正确 + 虚拟式得当 + ser/estar 准确 |

## 4. 阈值：先不动

四套预设都沿用 `confirm_score 85 / auto_pass_score 90 / max_attempts 3`。

理由：换 rubric 已经改变了评分分布，如果再同时调阈值，实测时分不清是维度变了还是门槛变了。等每种语言跑完金标集、看到均分与方差，再单独调阈值。

## 5. 接入方式

### 5.1 配置优先级

```text
显式 correction.rubric  >  correction.preset  >  按 app.language 推导  >  en
```

`correction.preset` 是新增字段（`en` / `ja` / `de` / `es`）。旧配置没有它时按 `app.language` 推导；`app.language` 也缺省时用 `en`，与现在行为一致。

### 5.2 代码骨架

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RubricPreset { En, Ja, De, Es }

impl Language {
    pub fn rubric_preset(self) -> RubricPreset {
        match self {
            Language::Ja => RubricPreset::Ja,
            Language::De => RubricPreset::De,
            Language::Es => RubricPreset::Es,
            _ => RubricPreset::En, // En / EnUs / EnGb
        }
    }
}

pub fn rubric_for(preset: RubricPreset) -> Rubric { /* 与四份 JSON 一致 */ }
```

### 5.3 维度需要带说明（建议同批做）

`RubricDimension` 目前只有 `name` / `weight`，模型只能靠名字猜「敬语与文体」具体指什么。建议加可选字段：

```rust
pub struct RubricDimension {
    pub name: String,
    pub weight: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}
```

旧配置缺该字段时按 `None` 解析，不破坏兼容；评分 prompt 把 `description` 拼在维度名后面。前端类型镜像与 `scripts/check-parity.mjs` 需要同步加字段。

## 6. 换 rubric 必须同时改 prompt

只换 rubric 不改 prompt，等于白换。`prompt.rs` 里这几处写死了英语：

| 位置 | 现状 | 需要改成 |
| :--- | :--- | :--- |
| `prompt.rs:60` | 「你是英语口语教练」 | 按目标语言取「英语 / 日语 / 德语 / 西班牙语」 |
| `prompt.rs:62-67` | 分档说明只提「用词地道、句式变化」 | 换成对应语言的考察点（见第 3 节） |
| `prompt.rs:71` | 「不超过 20 字的中文点评」 | 按 `ui_language` |
| `prompt.rs:76-79` | `upgrade` / `alternatives` 要求「更地道的英语」 | 改为目标语言 |

否则会出现「rubric 是日语四维、点评却按英语标准写」的错位。

## 7. 兼容性与迁移风险

1. **历史分数按维度名存**：`scores.dimensions_json` 存的是 `{name, score, comment}`（`store/src/sqlite.rs:43-54`）。切语言后旧分数不会丢，但「进步」视图若跨会话聚合维度均分，会把「语法」和「语法与助词」当成两个维度，出现样本为 0 的行。
   - 处理：按会话的 `rubric_preset` 分组聚合，或只聚合当前目标语言的会话。
2. **会话不记语言**：`sessions` 表没有 `target_language` / `rubric_preset`（`sqlite.rs:15-23`），恢复旧会话时无法判断该用哪套 rubric。
   - 处理：加列并默认 `en`，与现有行为一致。
3. **权重合计必须为 1.0**：`Rubric::weight_for` 找不到维度返回 0（`config.rs:735-743`），改名后旧名字静默变 0 分。建议加一条配置校验：维度权重和必须在 `[0.99, 1.01]`。
4. **评测集要按语言分开**：现有金标集是英语的，不能直接用来验证日语/德语/西语。

## 8. 验收清单

- [ ] 四份预设权重和均为 1.0（已核对）
- [ ] `en` 预设与当前默认 rubric 逐字一致，切换后分数分布不变
- [ ] 每种语言跑一遍金标集，记录均分、方差、通过率
- [ ] 切到 ja/de/es 后，评分 prompt 的教练语言、点评语言、`upgrade` 语言都正确
- [ ] 旧会话恢复后仍按原 rubric 解释，不被新预设改写
- [ ] 进步视图不出现跨语言维度混算
