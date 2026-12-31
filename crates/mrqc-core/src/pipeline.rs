//! 编排层：节点化流水线 + 端到端五节点（解析 → LLM 兜底 → 质控 → 汇总 → 导出）。

use std::collections::BTreeMap;
use std::time::Instant;

use organ_core::exit::OrganError;
use organ_core::json::JsonValue;
use organ_core::num::py_round;

use crate::knowledge::knowledge_status;
use crate::llm::{apply_fallback, llm_available, FallbackStats};
use crate::model::RecordCard;
use crate::parsers::{load_part_texts, parse_texts, PartTexts};
use crate::rules::{Finding, RuleEngine};
use crate::util::{py_path_name, py_path_str};

pub const CTX_CARD: &str = "card";
pub const CTX_PART_TEXTS: &str = "part_texts";
pub const CTX_FINDINGS: &str = "findings";
pub const CTX_TIMINGS: &str = "timings";
pub const CTX_SUMMARY: &str = "summary";
pub const CTX_N_RULES: &str = "n_rules";

pub const STATUS_LABELS: [(&str, &str); 3] = [
    ("pass", "通过"),
    ("fail", "不通过"),
    ("need_confirm", "待人工确认"),
];
pub const OVERALL_LABELS: [(&str, &str); 3] = [
    ("pass", "通过"),
    ("fail", "不通过"),
    ("need_confirm", "需人工复核"),
];

pub fn status_label(status: &str) -> String {
    STATUS_LABELS
        .iter()
        .find(|(k, _)| *k == status)
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| status.to_string())
}

pub fn overall_label(overall: &str) -> String {
    OVERALL_LABELS
        .iter()
        .find(|(k, _)| *k == overall)
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| overall.to_string())
}

#[derive(Debug, Clone)]
pub struct NodeResult {
    pub name: String,
    pub seconds: f64,
    pub ok: bool,
    pub error: String,
}

#[derive(Default)]
pub struct Ctx {
    pub card: Option<RecordCard>,
    pub part_texts: Option<PartTexts>,
    pub findings: Vec<Finding>,
    pub summary: Option<JsonValue>,
    pub n_rules: Option<i64>,
    pub timings: Vec<(String, f64)>,
    pub notes: Vec<String>,
}

impl Ctx {
    pub fn timings_json(&self) -> JsonValue {
        JsonValue::Object(
            self.timings
                .iter()
                .map(|(k, v)| (k.clone(), JsonValue::Float(*v)))
                .collect(),
        )
    }
}

type NodeFn = Box<dyn Fn(&mut Ctx) -> Result<(), OrganError>>;

/// 节点化流水线。任一节点失败：记录失败、停止后续节点、保留已完成结果。
pub struct Pipeline {
    pub name: String,
    node_names: Vec<String>,
    fns: Vec<NodeFn>,
    pub results: Vec<NodeResult>,
    pub success: Option<bool>,
}

impl Pipeline {
    pub fn new(name: &str) -> Pipeline {
        Pipeline {
            name: name.to_string(),
            node_names: Vec::new(),
            fns: Vec::new(),
            results: Vec::new(),
            success: None,
        }
    }

    pub fn add_node(&mut self, name: &str, f: NodeFn) -> Result<(), OrganError> {
        if self.node_names.iter().any(|n| n == name) {
            return Err(OrganError::value_error(format!("节点重复注册：{}", name)));
        }
        self.node_names.push(name.to_string());
        self.fns.push(f);
        Ok(())
    }

    pub fn node_names(&self) -> &[String] {
        &self.node_names
    }

    pub fn run(&mut self, ctx: &mut Ctx) {
        self.results.clear();
        self.success = None;
        for i in 0..self.fns.len() {
            let name = self.node_names[i].clone();
            let start = Instant::now();
            let outcome = (self.fns[i])(ctx);
            let seconds = start.elapsed().as_secs_f64();
            match outcome {
                Ok(()) => {
                    self.results.push(NodeResult {
                        name: name.clone(),
                        seconds,
                        ok: true,
                        error: String::new(),
                    });
                    ctx.timings.push((name, seconds));
                }
                Err(e) => {
                    let error = format!("{}: {}", e.name, e.message);
                    self.results.push(NodeResult {
                        name: name.clone(),
                        seconds,
                        ok: false,
                        error,
                    });
                    ctx.timings.push((name, seconds));
                    self.success = Some(false);
                    return;
                }
            }
        }
        self.success = Some(true);
    }
}

/// 结论清单 → 分级统计（口径与 eval.detect 一致）。
pub fn summarize(findings: &[Finding], n_rules: Option<i64>) -> JsonValue {
    let non_pass: Vec<&Finding> = findings.iter().filter(|f| f.status != "pass").collect();
    let mut sev: BTreeMap<String, i64> = BTreeMap::new();
    for f in &non_pass {
        *sev.entry(f.severity.as_str().to_string()).or_insert(0) += 1;
    }
    let overall = if findings.iter().any(|f| f.status == "fail") {
        "fail"
    } else if !non_pass.is_empty() {
        "need_confirm"
    } else {
        "pass"
    };
    let n_basis = non_pass.iter().filter(|f| f.basis.is_some()).count();
    let rate = if !non_pass.is_empty() {
        py_round(n_basis as f64 / non_pass.len() as f64, 4)
    } else {
        1.0
    };
    let n_fail = non_pass.iter().filter(|f| f.status == "fail").count();
    let n_need = non_pass
        .iter()
        .filter(|f| f.status == "need_confirm")
        .count();
    JsonValue::obj(vec![
        (
            "n_rules",
            match n_rules {
                Some(n) => JsonValue::Int(n),
                None => JsonValue::Null,
            },
        ),
        ("n_findings", JsonValue::Int(findings.len() as i64)),
        (
            "n_pass",
            JsonValue::Int((findings.len() - non_pass.len()) as i64),
        ),
        ("n_fail", JsonValue::Int(n_fail as i64)),
        ("n_need_confirm", JsonValue::Int(n_need as i64)),
        (
            "non_pass_severity",
            JsonValue::Object(
                sev.into_iter()
                    .map(|(k, v)| (k, JsonValue::Int(v)))
                    .collect(),
            ),
        ),
        ("basis_linkage_rate", JsonValue::Float(rate)),
        ("overall", JsonValue::str(overall)),
        ("overall_label", JsonValue::str(overall_label(overall))),
    ])
}

/// M4 LLM 兜底：低置信字段补抽。未配置静默走纯规则通路；失败降级不阻塞。
/// Returns stderr note lines (legacy prints them immediately; callers print in order).
pub fn run_llm_fallback(card: &mut RecordCard, part_texts: &PartTexts) -> Vec<String> {
    let stats: FallbackStats = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        apply_fallback(card, part_texts, None, None)
    })) {
        Ok(s) => s,
        Err(_) => {
            return vec!["[LLM兜底] 意外失败已降级纯规则通路".to_string()];
        }
    };
    if !stats.available {
        return Vec::new();
    }
    if !stats.reason.is_empty() {
        return vec![format!("[LLM兜底] {}", stats.reason)];
    }
    if stats.n_low_conf == 0 {
        return Vec::new();
    }
    vec![format!(
        "[LLM兜底] 低置信字段 {} 个：应用 {}（丢弃：quote 非逐字 {} / 数值或时间非法 {} / 其他 {}）",
        stats.n_low_conf,
        stats.n_applied,
        stats.n_dropped_quote,
        stats.n_dropped_range,
        stats.n_dropped_other
    )]
}

pub fn node_parse(input_dir: &str) -> NodeFn {
    let input = input_dir.to_string();
    Box::new(move |ctx: &mut Ctx| {
        if !std::path::Path::new(&input).is_dir() {
            return Err(OrganError::new(
                1,
                "FileNotFoundError",
                format!("输入目录不存在：{}", py_path_str(&input)),
            ));
        }
        let (part_texts, warnings) = load_part_texts(&input);
        let mut card = parse_texts(&part_texts);
        card.parse_warnings.splice(0..0, warnings);
        ctx.part_texts = Some(part_texts);
        ctx.card = Some(card);
        Ok(())
    })
}

pub fn node_llm_fallback() -> NodeFn {
    Box::new(|ctx: &mut Ctx| {
        let mut card = ctx.card.take().unwrap_or_default();
        if let Some(texts) = ctx.part_texts.clone() {
            let notes = run_llm_fallback(&mut card, &texts);
            ctx.notes.extend(notes);
        }
        ctx.card = Some(card);
        Ok(())
    })
}

pub fn node_check() -> NodeFn {
    Box::new(|ctx: &mut Ctx| {
        let engine = RuleEngine::builtin()?;
        let card = ctx.card.clone().unwrap_or_default();
        let texts = ctx.part_texts.clone().unwrap_or_default();
        ctx.findings = engine.check(&card, &texts);
        ctx.n_rules = Some(engine.rules.len() as i64);
        Ok(())
    })
}

pub fn node_summary() -> NodeFn {
    Box::new(|ctx: &mut Ctx| {
        ctx.summary = Some(summarize(&ctx.findings, ctx.n_rules));
        Ok(())
    })
}

pub fn node_export(report_path: &str) -> NodeFn {
    let out_path = report_path.to_string();
    Box::new(move |ctx: &mut Ctx| {
        if out_path.is_empty() {
            return Ok(());
        }
        crate::report::export_from_pipeline(
            ctx.card.as_ref().unwrap_or(&RecordCard::default()),
            &ctx.findings,
            &out_path,
            ctx.summary.as_ref(),
        )
    })
}

/// 按 plan/03 §6 组装五节点流水线（LLM 兜底节点常驻，未配置时内部静默跳过）。
pub fn build_pipeline(
    input_dir: &str,
    report_path: &str,
    use_llm: bool,
) -> Result<Pipeline, OrganError> {
    let mut pipe = Pipeline::new("mrqc");
    pipe.add_node("解析", node_parse(input_dir))?;
    if use_llm {
        pipe.add_node("LLM兜底", node_llm_fallback())?;
    }
    pipe.add_node("质控", node_check())?;
    pipe.add_node("汇总", node_summary())?;
    pipe.add_node("导出", node_export(report_path))?;
    Ok(pipe)
}

/// Helpers for `mrqc demo` and `web` status.
pub fn knowledge_summary() -> (usize, usize, usize) {
    let ks = knowledge_status();
    (ks.raw, ks.blocks, ks.rules)
}

pub fn path_name(p: &str) -> String {
    py_path_name(p)
}

pub fn llm_status_text() -> String {
    if llm_available() {
        "已配置".to_string()
    } else {
        "未配置（自动走纯规则通路）".to_string()
    }
}
