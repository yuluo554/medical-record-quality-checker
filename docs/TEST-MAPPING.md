# 测试映射与等价性清单（legacy Python 185 项 → Rust 180 测试）

- legacy Python：v0.2.0，本机缺 fastapi 时收集 **185 项**（README 旧写 192 项 → 因 `test_web.py` 模块级 `importorskip` 少 7 项，`test_readme_reported_test_count_matches_collected` 必红——即方案报告 §10 第 4 条的既有问题）。
- Rust 重写：`cargo test` 默认 feature **179 个测试**；`cargo test --all-features` 启用 `web` 后 **180 个测试**（新增 `web_server::real_axum_multipart_smoke`）。每个 Rust 测试常聚合多条 legacy 断言（如解析测试循环全部 60+54 份病历）。
- **测试计数守门修正**：Rust 侧不再用“README 写的数字 == pytest 收集数”硬锁（旧机制受可选 extra 缺失影响必红），改为本映射表 + README 写明当前实际计数（默认 179 / all-features 180），CI 以 `cargo test --all-features` 全绿为准。

| legacy 测试文件 | legacy 项数 | Rust 测试文件 | Rust 测试数（默认 / all-features） | 说明 |
|---|---:|---|---:|---|
| `test_card.py` | 3 | `card_and_rules.rs`（card 部分） | 3 | FieldValue 置信度边界、RecordCard 往返、空卡 |
| `test_rules.py` | 7 | `card_and_rules.rs`（rules 部分） | 8 | 无依据拒载、未知 type/channel/severity、门控、分派覆盖、空规则库 |
| `test_checks.py` | 25 | `checks_tests.rs` | 30 | 七类 check_type 正反例 + 规则库门控 + R-TL-08 修复回归 |
| `test_parsers.py` | 18 | `parsers_tests.rs` | 19 | 60 samples + 54 paired 全量对账（聚合 114 份语料）、告警、证据逐字 |
| `test_knowledge.py` + `test_packaging.py` | 14 + 4 | `knowledge_tests.rs`（+ `datagen_tests::template_files_present`） | 15 | blocks 引文对撞 raw、规则 ↔ blocks 一对一、复核锚、包内知识库计数 33/42 |
| `test_parse_f1.py` | 12 | `parse_f1_tests.rs` | 14 | 路径级计数、知识派生排除、证据校验、cap_001 + 60 份微平均 |
| `test_detect_paired.py` | 4 | `detect_tests.rs` | 5 | 54 份对账：干净误报 0、14×3/3、45 条非 pass、F-TIME-03 need_confirm |
| `test_pipeline.py` + `test_pipeline_stages.py` | 3 + 7 | `pipeline_tests.rs` | 10 | 顺序/耗时/失败即停、summarize 口径、五节点真实病历、use_llm=False、导出节点 |
| `test_report.py` | 3 | `report_tests.rs`（`report` feature） | 5 | 内容、依据/证据/建议、0 外链、无时间戳/用户名、字节确定性、默认 summary |
| `test_datagen.py` | 12 | `datagen_tests.rs` | 12 | MT19937 对撞 CPython、位级可复现、verify、缺陷 ID 表、仓内数据 DoD、**全量数据集重生成逐字节一致** |
| `test_llm_client.py` | 21 | `llm_tests.rs`（client 部分 21）+ `llm_env_tests.rs` | 21 + 1 | 全部离线 mock：重试/退避/4xx 不重试/截断修复/JSON 模式/qwen enable_thinking |
| `test_llm_fallback.py` | 21 | `llm_tests.rs`（fallback 部分 16） | 16 | 触发阈值、候选行压缩/上限、防幻觉逐字回验、数值/时间校验、降级路径 |
| `test_cli.py` | 14 | `crates/mrqc-cli/tests/cli_tests.rs` | 16 | 版本、argparse 契约、demo、parse/check/run、benchmark、datagen、缺依赖 |
| `test_cli_encoding.py` | 2 | （由全局输出层与 diff_harness 覆盖） | 0 直接 | Rust 统一以 UTF-8 字节写出（Windows 自动 CRLF），无 Python 控制台编码层；`cli_contract` 差分覆盖中文输出 |
| `test_web.py` | 7（缺 fastapi 时 0） | `web_tests.rs`（4）+ `web_server.rs`（1，feature `web`） | 4 + 1 | 0 外链单页、status 形状、multipart 上传、/docs /redoc 404、真实 axum HTTP 冒烟 |
| `test_extras_guard.py` | 6 | Cargo features + `web_tests`/`llm_tests` + CI | — | legacy 的 extras 声明/惰性导入守门映射为 Cargo `dep:` 可选依赖 + feature 默认关闭（web/llm），默认构建零网络依赖 |
| `test_ci_workflow.py` | 6 | `.github/workflows/ci.yml` + `.gitattributes` + `tools/check_data_sha256.py` | — | CI 重写为双轨（Rust 矩阵 + legacy Python + 差分 + 数据 sha256）；旧 workflow 结构断言随 legacy 分支保留 |
| `test_readme_consistency.py` | 1 | 本文件（人工可核对映射） | — | 旧“README 数字 vs pytest 收集数”必红守门取消；README 实写默认 179 / all-features 180 |
| `test_version_single_source.py` | 2 | Cargo workspace 单一版本 + `cli_tests::version_flag` | 1 | 版本只在根 `Cargo.toml` 的 `[workspace.package] version` 维护（0.2.0，保持 CLI 字节等价），全 crate `version.workspace = true` |
| **合计** | **185** | | **179 / 180** | 另：`organ-core` vendored crate 自带测试在差分子目录时保留上游测试说明；mrqc 侧 `cargo test --all-features` 共 180 |

## 差分等价性（`harness/diff_harness.py`）

- 最近一次结果：**344 / 344 用例通过**（见 `bench/results/diff.json` / `diff.md`）。
- 覆盖：CLI 契约 22（help/version/argparse 报错逐字节）、parse 114（60 samples + 54 paired）、check 112（逐字节）、run 60（时间戳型 `timings` 规格化后逐字节）、边界目录 15（空目录/未知 txt/重复部件/缺主诉/不存在目录 × parse/check/run）、benchmark 9、datagen 3（stdout + 生成树逐字节）、report 5（docx 文本结构 = legacy、0 外链、无时间戳/用户名、确定性）。
- **已知 legacy 缺陷（4 个例外用例，单独断言）**：`data/samples/cap_007`、`cap_009` 的危急值处置时间早于报告时间；legacy `rules/checks.py` 的 R-TL-08 取 `min(r for r in reports if h > r)`，在违例且无更早报告时抛 `ValueError: min() iterable argument is empty`，导致 legacy `check` / `run` 崩溃（exit 1）。Rust 修正了符号（取 `h < r` 中最早报告）并正常产出 R-TL-08 fail 结论（exit 0）；这 4 个用例在报告中记为 `known_legacy_bug_fixed`，其余 340 个用例为 legacy vs Rust 逐字节一致。
- datagen 样例级（9 份干净 / 14×2+6 配对）与全量（60 份 samples / 14×3+12 配对）生成树与 legacy **逐文件 sha256 一致**（仅 `.gitkeep` 属仓库占位文件不复写）。
