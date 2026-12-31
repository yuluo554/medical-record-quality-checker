//! # mrqc-core
//!
//! 出院病历内涵质控核心库：六部件解析 → 病历参数卡（IR）→ 规则引擎（七类 check_type）→
//! 评测基准（parse F1 / detect）→ docx 报告 → 合成病历生成器（datagen）→
//! 低置信字段 LLM 兜底（可选 feature `llm`）→ Web 面板（可选 feature `web`）。
//!
//! 知识库 blocks/rules 与病种模板编译期内嵌（字节冻结随二进制）；
//! 行为与 legacy Python 版（v0.2.0）逐字节对齐，详见 README 与 wave2 报告。

pub mod datagen;
pub mod eval;
pub mod knowledge;
pub mod llm;
pub mod model;
pub mod parsers;
pub mod pipeline;
pub mod report;
pub mod rules;
pub mod util;
pub mod web;
pub mod web_logic;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
