# medical-record-quality-checker

[![CI](https://github.com/yuluo554/medical-record-quality-checker/actions/workflows/ci.yml/badge.svg)](https://github.com/yuluo554/medical-record-quality-checker/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

**出院病历内涵质控智能审核系统**——形式+内涵双通道质控、规范依据关联、内置可复现评测基准。规则优先，LLM 仅兜底。

> **免责声明**：本系统只做病历**书写质量与记录一致性**质控，**不是临床决策支持工具**，不提供任何诊断或治疗建议。内置数据全部为合成数据（患者身份虚构），不构成诊疗依据。

> **状态：v0.2.0 的 Rust 重写版**（`main` 分支）。旧 Python 实现完整保留在 [`legacy` 分支](https://github.com/yuluo554/medical-record-quality-checker/tree/legacy) 与旧 tag `v0.2.0`，作为逐字节差分 oracle；本分支全量为 Rust（`mrqc-core` 库 + `mrqc` 单二进制），数据包（830 文件 + 知识库 blocks/rules）逐字节冻结。

## 为什么做这个

病历质控分两层：形式质控（错别字、格式、漏项）已有成熟工具；**内涵质控**（诊断与用药一致性、手术与病程记录矛盾、检验结果自洽性等临床逻辑问题）是行业痛点——人工抽查难以发现，且直接关联医保拒赔与医疗纠纷风险。本项目提供开源可复现的参考实现：

六类病历部件（入院记录/病程记录/手术记录/出院记录/医嘱单/检验检查报告）解析成统一的**病历参数卡**（字段-值-单位-置信度-证据），跨文档一致性质控归约为参数卡上的结构化比对——每条结论强制挂规范依据（文号+条款+原文摘录），无法机械判定的输出“待人工确认”。

## 特性

| 能力 | 状态（Rust） |
|---|---|
| 病历参数卡统一中间表示（schema + 契约测试） | ✅ `mrqc-core::model` |
| 六部件解析器 → 参数卡（解析 F1=1.0000，TP=7664） | ✅ `mrqc-core::parsers` |
| 规则引擎（7 类 check_type + only_if 门控；无依据规则拒绝加载） | ✅ `mrqc-core::rules` |
| 三层知识库（5 份规范原文 → 42 条文块 → 33 条规则，编译期内嵌） | ✅ `mrqc-core::knowledge` |
| 端到端五节点流水线 `mrqc run`（解析→LLM兜底→质控→汇总→导出） | ✅ `mrqc-core::pipeline` |
| 合成病历生成器（固定 seed 位级可复现，MT19937 对撞 CPython） | ✅ `mrqc-core::datagen` + `mrqc datagen` |
| 解析 F1 基准 / 配对集检出基准 | ✅ `mrqc benchmark parse\|detect` |
| docx 质控报告（0 外链、无时间戳/用户名、字节确定性） | ✅ `report` feature（默认开启） |
| Web 面板（axum 单页 0 外链，multipart 上传） | ✅ 可选 `web` feature（默认关闭，不联网） |
| LLM 兜底（防幻觉三件套 + 失败降级纯规则） | ✅ 可选 `llm` feature（默认关闭，不联网；未配置自动降级） |

## 快速开始

要求：Rust **≥ 1.80**（stable；本机验证 1.95）。默认构建零网络依赖（知识库/模板 `include_str!` 编译期内嵌）。

```bash
cargo build --release
# 产物：target/release/mrqc(.exe)

mrqc demo                                  # 架构自检演示
mrqc parse --input data/samples/cap_001    # 部件目录 → 病历参数卡 JSON
mrqc check --input data/samples/cap_001    # 部件目录 → 质控结论 JSON（含规范依据）
mrqc run   --input data/paired/defect_C-LAB-02_01               # 端到端结论 JSON + 分级统计
mrqc run   --input data/paired/defect_C-LAB-02_01 --report out.docx  # + docx 质控报告
mrqc benchmark parse                       # 解析 F1 基准（门槛 F1 ≥ 0.95）
mrqc benchmark detect                      # 端到端检出（门槛：检出率 ≥ 0.95 且干净集误报 0）
mrqc datagen --out data/samples --count 60 --seed 20261003      # 合成干净集（等价 python -m mrqc.datagen）
mrqc datagen --out data/paired --paired --per-defect 3 --seed 20261004
mrqc datagen --verify data/samples data/paired
```

可选 feature（默认关闭；`web`/`llm` 均不主动联网）：

```bash
cargo build --release --features web      # 启用 `mrqc web --host 127.0.0.1 --port 8000`（axum，0 外链单页）
cargo build --release --features llm      # 启用 LLM 兜底（reqwest，OpenAI 兼容；仅环境变量配置后调用）
# 环境变量：MRQC_LLM_BASE_URL / MRQC_LLM_API_KEY / MRQC_LLM_MODEL / MRQC_LLM_TIMEOUT / MRQC_LLM_CONF_THRESHOLD
```

退出码与 legacy 一致：`0` 正常；`1` 存在阻断/未达标/流水线失败；`2` 输入/参数/缺依赖错误；`3` 为 organ-core 契约违约保留（mrqc 当前无此路径）。

## 内置评测基准

基准零 API 依赖、可重复（纯规则通路 + 固定 seed 合成数据；LLM 未配置即等效基准环境）。

| 基准 | 指标 | 门槛 | 当前值 |
|---|---|---|---|
| 解析 F1（`mrqc benchmark parse`） | 字段路径级微平均 P / R / F1（samples 60 份，TP=7664） | F1 ≥ 0.95 | **P = R = F1 = 1.0000** |
| 端到端检出（`mrqc benchmark detect`） | 植入缺陷主缺陷检出率（paired 54 份 = 42 缺陷 + 12 干净对照） | ≥ 0.95 | **100%（45/45）** |
| 同上 | 干净对照误报 / 期望外非 pass 结论 | 0 / 0 | **0 / 0** |
| 同上 | 非 pass 结论依据关联率 | — | **100%** |

口径：`need_confirm` 计入非 pass 与检出；`F-TIME-03` 依据“待核对”以 `need_confirm` 形式检出。与 legacy 输出**逐字节一致**（`bench/results/parse_f1.json`、`bench/results/detect.json`、`bench/results/diff.json`）。

## 基准：legacy Python vs Rust（三口径，如实报告）

同一台 Windows 机器、同一冻结输入（`data/` 60 samples / 54 paired），3 轮取“轮中位数之中位数”，完整数据见 `bench/results/bench.json` / `bench.md`（`harness/bench_harness.py` 可复跑）：

| 口径 | 指标 | legacy 中位 ms | Rust 中位 ms | 倍数 |
|---|---|---:|---:|---:|
| cold | 冷启动 `demo` | 221.8 | 21.9 | **10.1×** |
| cold | 冷启动 `benchmark parse`（60 份） | 291.6 | 101.1 | 2.9× |
| cold | 冷启动 `benchmark detect`（54 份） | 191.8 | 68.9 | 2.8× |
| inproc | `benchmark parse`（60 份解析+对账） | 188.5 | 69.1 | 2.7× |
| inproc | 单份 `run`（解析→质控→汇总+输出） | 4.07 | 0.985 | **4.1×** |
| inproc | CLI `benchmark detect`（54 份） | 83.9 | 52.2 | 1.6× |
| inproc | `detect` 评测（54 份） | 92.0 | 54.3 | 1.7× |
| pure | 规则引擎 check（单份卡片，33 条规则） | 0.128 | 0.032 | 4.0× |
| pure | 单份六部件解析（预载文本，零 IO） | 0.218 | 0.086 | 2.5× |
| pure | 60 份六部件解析（预载文本，零 IO） | 18.1 | 5.22 | 3.5× |

**诚实结论（不虚报 100×，也不把未达成的目标写成达成）**：

- 计划报告给出的预期区间是 **15–40×**；本次在本机实测为 **1.6–10×**（inproc 2–4×、cold demo ~10×、pure 2–4×），**未达成 15–40×**。
- 原因（已分解实测）：`benchmark parse` 的 60 份口径包含逐份读取 6 个部件 txt + `truth.json`；本机 Windows 每次读 7 个小文件的中位耗时 ~0.27 ms（60 份约 16 ms 纯 IO 地板），`truth.json` 解析 ~0.10 ms/份，合计已占 Rust 总耗时（~69 ms）的大头；同时 legacy 侧的 188 ms 中解析/规则本身只占一小部分。
- 计划基线是 inproc parse 146.64 ms / run 4.62 ms / detect 71.44 ms；本机同日复测 legacy 为 188.5 / 4.07 / 92.0 ms（受并发任务与机器负载影响 ±30–50%）。Rust 60 份**纯解析** 5.2 ms 落在计划绝对目标 4–8 ms 内，但同机 Python 纯解析实测仅 18.1 ms（非 146.6 ms），故倍数 3.5×。
- 已做的真实优化：规则引擎编译期缓存、`evaluate_record` 单次目录扫描（省掉 legacy 的二次读盘）、对账/证据校验零路径分配（仅不一致时构造路径）、UTF-8 单次校验。
- 冷启动受 Windows 进程创建地板（~10–19 ms）封顶，上限约 8–15×（demo 实测 10.1×）。

## 架构（Rust workspace）

```text
Cargo.toml                      workspace（version 单一来源 0.2.0）
crates/mrqc-core/src/
  model.rs                      病历参数卡 IR（FieldValue/Evidence/RecordCard，JSON 键序同 legacy）
  parsers.rs                    六部件解析器（regex + 槽位，告警口径同 legacy）
  knowledge.rs                  药物字典 + 编译期内嵌 blocks/rules（33 规则 / 42 条文块）
  rules.rs                      Rule/RuleEngine + 七类 check_type（含 R-TL-08 legacy 崩溃修复）
  pipeline.rs                   Pipeline 编排 + 五节点 + summarize + LLM 兜底接线
  eval.rs                       parse_f1（路径级对账/证据逐字校验）+ detect（配对集对账）
  report.rs                     docx 导出（feature report：zip + 手写 OOXML，0 外链/无时间戳/确定性）
  datagen/                      MT19937(CPython) + spec/render/inject/verify（位级可复现）
  llm.rs                        JSON 截断修复 + 兜底回验 + 客户端（feature llm，默认无网络桩）
  web_logic.rs / web.rs         axum 单页 + /api/status + /api/check（feature web）+ 共享纯逻辑
  util.rs                       Python 兼容：splitlines/空白/Path 显示/日期运算/py_eq
crates/mrqc-cli/src/            mrqc 单二进制（lib.rs 为可进程内调用的 run_main，main.rs 写 stdout/stderr）
vendor/organ-core/              共享框架 vendored（零依赖：确定性 JSON/exit/cli/io；来源见 VENDORED.md）
data/                           冻结数据包（samples/paired/templates/knowledge.raw + MANIFEST.sha256）
src/mrqc/knowledge/data/        冻结知识库 blocks/rules（保留 legacy 路径，1:1 sha256 可对照）
harness/                        diff_harness.py / bench_harness.py / py_inproc_driver.py
tools/check_data_sha256.py      数据包 sha256 逐字节对撞
bench/results/                  差分与基准实测结果（JSON + Markdown）
```

## 数据包冻结

- `data/`（830 文件 / 4,776,136 B：60 samples + 54 paired 含 `truth.json`/`defects.json` + 3 病种模板 + 规范原文/PDF）与 `src/mrqc/knowledge/data/`（5 blocks + 2 rules + .gitkeep）**逐字节冻结**，共 839 文件 / 4,833,332 B。
- `data/MANIFEST.sha256` 记录全部 839 个文件 sha256；`python tools/check_data_sha256.py` 对撞并检测多余/缺失文件。知识库与模板通过 `include_str!` 编译进二进制（运行时零外部数据依赖，单二进制可跑 `check/benchmark/datagen`）。

## 测试与等价性

- `cargo test`：默认 feature **179 个测试**全绿；`cargo test --all-features`（启用 `web`+`llm`）**180 个测试**全绿；`cargo clippy --all-targets --all-features -- -D warnings` 与 `cargo fmt --all -- --check` 全绿。
- 测试映射：`docs/TEST-MAPPING.md`（legacy 185 项 → Rust 180 测试；逐条说明对应关系）。原 legacy README 自述 192 项在缺 fastapi 时只收集 185 导致 `test_readme_reported_test_count_matches_collected` 必红的问题，在 Rust 侧通过“映射表 + 实际计数（179/180）”消除，不再用收集数硬锁 README。
- 差分：`python harness/diff_harness.py --legacy <旧版 checkout> --json bench/results/diff.json --md bench/results/diff.md` → **344/344 通过**（parse 114 / check 112 / run 60 逐字节，timing 行规格化；CLI 契约 22；边界目录 15；benchmark 9；datagen 3；report 5；另 4 个已知 legacy 崩溃用例单独断言）。
- docx 报告：与 legacy 文本结构一致（段落 + 表格）；rels 无 `TargetMode="External"`；无 `docProps/core.xml`/时间戳/用户名；两次导出字节一致。
- **已修复的 legacy 缺陷**：`R-TL-08`（危急值处置早于报告）在 legacy 因 `min()` 空序列崩溃（`cap_007`/`cap_009` 的 `check`/`run` exit 1）；Rust 修正为取最早的报告时间并正常产出 fail 结论。

## 与 legacy 的差异 / 迁移

| 旧入口（legacy 分支 / tag `v0.2.0`） | 新入口（Rust，main） |
|---|---|
| `python -m mrqc` / `mrqc`（pip 入口） | `mrqc`（`target/release/mrqc`） |
| `python -m mrqc.datagen ...` | `mrqc datagen ...` |
| `python -m mrqc.web --port 8000` | `mrqc web --port 8000`（需 `--features web` 构建） |
| `pip install 'mrqc[report]'` | 默认 `report` feature（`cargo build --release` 即含 docx 导出） |
| `pip install 'mrqc[web]'` | `cargo build --release --features web` |
| LLM 环境变量（stdlib urllib） | 同名环境变量 + `--features llm`（reqwest blocking，仅配置后调用） |
| Python 模块 `mrqc.models/parsers/rules/...` | 库 `mrqc_core::model/parsers/rules/...`（不保留 Python API） |

- 逐字节等价范围：`parse`/`check`/`benchmark parse`/`benchmark detect`/`datagen`/`--version`/argparse 报错全部与 legacy 一致；`run` 仅 `timings` 数值与 `[耗时]` 行因实时耗时不同（键序与格式一致）；`demo` 的能力状态行（report/web/LLM 可用性）按编译 feature 与环境如实显示。
- `src/mrqc/knowledge/data/` 路径沿用 legacy 以保持知识库文件 sha256 可与 legacy 分支 1:1 对照；该目录在 Rust 侧仅作冻结数据（编译期内嵌），不含 Python 代码。
- `plan/` 与 `docs/demo_video_script.md` 为 legacy 阶段历史文档，保留备查（不再随构建生效）。
- 旧 tag `v0.2.0` 与 `legacy` 分支永久可取旧 Python 实现；本分支合并后打 tag `v0.2.0-rust`。

## 限制

- 输入为文本格式病历部件；打印体扫描件（OCR）不支持。
- 规则依据 5 份公开卫健委文件，`basis.status` 标注已核对/待核对；未核对条目只产出“待人工确认”。
- 合成病历使用 3 个常见病种模板（社区获得性肺炎、急性阑尾炎、胆囊结石），不能替代真实临床数据验证。
- LLM 兜底仅在启用 `llm` feature 且配置环境变量后生效，只对低置信字段补抽并逐条防幻觉回验；失败自动降级纯规则通路。
- 已知等价例外：R-TL-08 修复导致的 `cap_007`/`cap_009` 行为差异（见上）；`run`/`demo` 的耗时数值与能力状态行。

## License

[MIT](LICENSE)
