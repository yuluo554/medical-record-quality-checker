//! 评测基准：解析 F1（parse_f1）与配对集端到端检出（detect）。1:1 port of legacy `mrqc.eval`.

use std::collections::BTreeMap;

use organ_core::exit::OrganError;
use organ_core::json::{py_repr_str, JsonValue};
use organ_core::num::py_round;

use crate::model::RecordCard;
use crate::parsers::{load_part_texts, PartTexts};
use crate::rules::{Finding, RuleEngine};
use crate::util::{jstr, prefix_chars, py_eq, py_path_str, py_splitlines};

// ================================================================ parse_f1

const LIST_FIELDS: [(&str, &[&str]); 5] = [
    ("diagnoses", &["type", "name"]),
    (
        "surgeries",
        &[
            "name",
            "start_time",
            "duration_min",
            "surgeon",
            "anesthesia",
            "incision_healing",
            "assistants",
        ],
    ),
    (
        "medications",
        &[
            "drug_name",
            "dose",
            "dose_unit",
            "route",
            "frequency",
            "start_time",
            "stop_time",
            "is_antibiotic",
            "antibiotic_level",
            "purpose",
        ],
    ),
    (
        "labs",
        &[
            "item_name",
            "value",
            "value_text",
            "unit",
            "abnormal_flag",
            "is_critical",
            "report_time",
        ],
    ),
    ("signatures", &["role", "name", "date"]),
];
const TIMELINE_FIELDS: [&str; 4] = ["event", "time", "source_part", "detail"];
const PATIENT_KEYS: [&str; 8] = [
    "name",
    "gender",
    "age",
    "department",
    "bed",
    "admission_date",
    "discharge_date",
    "hospital_days",
];

#[derive(Debug, Clone, Default)]
pub struct Counts {
    pub tp: i64,
    pub fp: i64,
    pub fn_: i64,
    pub fp_paths: Vec<String>,
    pub fn_paths: Vec<String>,
}

impl Counts {
    pub fn add_tp(&mut self) {
        self.tp += 1;
    }
    pub fn add_fp(&mut self, path: &str) {
        self.fp += 1;
        self.fp_paths.push(path.to_string());
    }
    pub fn add_fn(&mut self, path: &str) {
        self.fn_ += 1;
        self.fn_paths.push(path.to_string());
    }
    pub fn merge(&mut self, other: &Counts) {
        self.tp += other.tp;
        self.fp += other.fp;
        self.fn_ += other.fn_;
        self.fp_paths.extend(other.fp_paths.iter().cloned());
        self.fn_paths.extend(other.fn_paths.iter().cloned());
    }
}

/// `_value_of(node)`: FieldValue dict -> .value (None if null); plain value as-is; None -> None.
pub fn value_of(node: Option<&JsonValue>) -> Option<&JsonValue> {
    let v = node?;
    if matches!(v, JsonValue::Null) {
        return None;
    }
    if v.as_object().is_some() && v.get("value").is_some() {
        match v.get("value") {
            Some(JsonValue::Null) | None => None,
            Some(other) => Some(other),
        }
    } else {
        Some(v)
    }
}

fn array_slice(v: Option<&JsonValue>) -> &[JsonValue] {
    match v {
        Some(JsonValue::Array(items)) => items,
        _ => &[],
    }
}

enum Seg<'a> {
    Key(&'a str),
    Idx(usize),
}

fn join_path(segs: &[Seg]) -> String {
    let mut out = String::new();
    for seg in segs {
        match seg {
            Seg::Key(k) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(k);
            }
            Seg::Idx(i) => {
                out.push('[');
                out.push_str(&i.to_string());
                out.push(']');
            }
        }
    }
    out
}

fn compare_fv(
    truth: Option<&JsonValue>,
    parsed: Option<&JsonValue>,
    segs: &mut Vec<Seg>,
    counts: &mut Counts,
) {
    if matches!(truth, Some(JsonValue::Array(_))) || matches!(parsed, Some(JsonValue::Array(_))) {
        let tl = array_slice(truth);
        let pl = array_slice(parsed);
        let n = tl.len().max(pl.len());
        for j in 0..n {
            segs.push(Seg::Idx(j));
            compare_fv(tl.get(j), pl.get(j), segs, counts);
            segs.pop();
        }
        return;
    }
    let tv = value_of(truth);
    let pv = value_of(parsed);
    if tv.is_none() && pv.is_none() {
        return;
    }
    let equal = match (tv, pv) {
        (Some(a), Some(b)) => py_eq(a, b),
        _ => false,
    };
    if equal {
        counts.add_tp();
        return;
    }
    if tv.is_some() {
        let path = join_path(segs);
        counts.add_fn(&path);
    }
    if pv.is_some() {
        let path = join_path(segs);
        counts.add_fp(&path);
    }
}

fn labs_skip(elem: &JsonValue, name: &str) -> bool {
    name == "item_name" && elem.as_object().is_some() && value_of(elem.get("value_text")).is_some()
}

fn compare_list(
    truth: Option<&JsonValue>,
    parsed: Option<&JsonValue>,
    base: &str,
    fields: &[&str],
    counts: &mut Counts,
    skip_labs: bool,
) {
    let tl = array_slice(truth);
    let pl = array_slice(parsed);
    let n = tl.len().max(pl.len());
    for i in 0..n {
        let t = tl.get(i);
        let p = pl.get(i);
        for name in fields {
            if skip_labs {
                if let Some(te) = t {
                    if labs_skip(te, name) {
                        continue;
                    }
                }
                if let Some(pe) = p {
                    if labs_skip(pe, name) {
                        continue;
                    }
                }
            }
            match (t, p) {
                (None, _) => {
                    if value_of(p.and_then(|e| e.get(name))).is_some() {
                        let path = format!("{}[{}].{}", base, i, name);
                        counts.add_fp(&path);
                    }
                }
                (_, None) => {
                    if value_of(t.and_then(|e| e.get(name))).is_some() {
                        let path = format!("{}[{}].{}", base, i, name);
                        counts.add_fn(&path);
                    }
                }
                (Some(te), Some(pe)) => {
                    let mut segs: Vec<Seg> = Vec::with_capacity(6);
                    segs.push(Seg::Key(base));
                    segs.push(Seg::Idx(i));
                    segs.push(Seg::Key(name));
                    compare_fv(te.get(name), pe.get(name), &mut segs, counts);
                }
            }
        }
    }
}

/// truth 参数卡 JSON ↔ 解析参数卡 JSON → 路径级计数。
pub fn compare_cards(truth: &JsonValue, parsed: &JsonValue) -> Counts {
    let mut counts = Counts::default();
    let t_patient = truth.get("patient");
    let p_patient = parsed.get("patient");
    for key in PATIENT_KEYS {
        compare_fv(
            t_patient.and_then(|x| x.get(key)),
            p_patient.and_then(|x| x.get(key)),
            &mut vec![Seg::Key("patient"), Seg::Key(key)],
            &mut counts,
        );
    }
    for (section, fields) in LIST_FIELDS {
        compare_list(
            truth.get(section),
            parsed.get(section),
            section,
            fields,
            &mut counts,
            section == "labs",
        );
    }
    compare_list(
        truth.get("timeline"),
        parsed.get("timeline"),
        "timeline",
        &TIMELINE_FIELDS,
        &mut counts,
        false,
    );
    counts
}

pub fn f1_from_counts(counts: &Counts) -> (f64, f64, f64) {
    let p_den = (counts.tp + counts.fp) as f64;
    let r_den = (counts.tp + counts.fn_) as f64;
    let precision = if p_den != 0.0 {
        counts.tp as f64 / p_den
    } else {
        0.0
    };
    let recall = if r_den != 0.0 {
        counts.tp as f64 / r_den
    } else {
        0.0
    };
    let f1 = if precision + recall != 0.0 {
        2.0 * precision * recall / (precision + recall)
    } else {
        0.0
    };
    (precision, recall, f1)
}

fn walk_evidence<'a>(
    node: &'a JsonValue,
    segs: &mut Vec<Seg<'a>>,
    part_texts: &PartTexts,
    violations: &mut Vec<String>,
) {
    match node {
        JsonValue::Object(pairs) => {
            if let Some(JsonValue::Array(evs)) = node.get("evidence") {
                for ev in evs {
                    let part = jstr(ev.get("part"), "");
                    let quote = jstr(ev.get("quote"), "");
                    match part_texts.get(&part) {
                        None => {
                            violations.push(format!(
                                "{}: 证据部件不存在：{}",
                                join_path(segs),
                                part
                            ));
                        }
                        Some(text) => {
                            if quote.is_empty() || !text.contains(&quote) {
                                violations.push(format!(
                                    "{}: 摘录非部件 {} 原文逐字子串：{}",
                                    join_path(segs),
                                    part,
                                    py_repr_str(prefix_chars(&quote, 50))
                                ));
                            }
                        }
                    }
                }
            }
            for (k, v) in pairs {
                segs.push(Seg::Key(k));
                walk_evidence(v, segs, part_texts, violations);
                segs.pop();
            }
        }
        JsonValue::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                segs.push(Seg::Idx(i));
                walk_evidence(v, segs, part_texts, violations);
                segs.pop();
            }
        }
        _ => {}
    }
}

/// 参数卡全部 Evidence.quote 必须是所指部件原文的逐字子串（防幻觉纪律）。
pub fn validate_evidence(card: &JsonValue, part_texts: &PartTexts) -> Vec<String> {
    let mut violations = Vec::new();
    for section in [
        "patient",
        "diagnoses",
        "surgeries",
        "medications",
        "labs",
        "timeline",
        "signatures",
    ] {
        if let Some(node) = card.get(section) {
            let mut segs: Vec<Seg> = vec![Seg::Key(section)];
            walk_evidence(node, &mut segs, part_texts, &mut violations);
        }
    }
    violations
}

#[derive(Debug, Clone)]
pub struct RecordEval {
    pub record: String,
    pub counts: Counts,
    pub precision: f64,
    pub recall: f64,
    pub f1: f64,
    pub parse_warnings: Vec<String>,
    pub evidence_violations: Vec<String>,
}

fn read_json_file(path: &std::path::Path) -> Result<JsonValue, OrganError> {
    let label = path.to_string_lossy().to_string();
    let text =
        std::fs::read_to_string(path).map_err(|e| organ_core::io::py_os_error(&label, &e))?;
    organ_core::json::parse(&text).map_err(|e| OrganError::json_error(&e))
}

/// 单份病历：解析 + truth 对账 + 证据校验 → 指标明细。
pub fn evaluate_record(record_dir: &str) -> Result<RecordEval, OrganError> {
    let dir = std::path::Path::new(record_dir);
    let truth = read_json_file(&dir.join("truth.json"))?;
    // Single pass over the record directory (legacy parsed and re-loaded parts
    // twice; Rust reuses the same part_texts for evidence validation).
    let (part_texts, warnings) = load_part_texts(record_dir);
    let mut card = crate::parsers::parse_texts(&part_texts);
    card.parse_warnings.splice(0..0, warnings);
    let card_json = card.to_json();
    let counts = compare_cards(&truth, &card_json);
    let violations = validate_evidence(&card_json, &part_texts);
    let (precision, recall, f1) = f1_from_counts(&counts);
    Ok(RecordEval {
        record: crate::util::py_path_name(record_dir),
        counts,
        precision,
        recall,
        f1,
        parse_warnings: card.parse_warnings.clone(),
        evidence_violations: violations,
    })
}

pub fn sorted_subdirs(data_dir: &str) -> Result<Vec<std::path::PathBuf>, OrganError> {
    let path = std::path::Path::new(data_dir);
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    let rd = std::fs::read_dir(path)
        .map_err(|e| organ_core::io::py_os_error(&py_path_str(data_dir), &e))?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            dirs.push(p);
        }
    }
    dirs.sort_by(|a, b| {
        let na = a
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let nb = b
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        na.cmp(&nb).then_with(|| {
            a.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .cmp(&b.file_name().unwrap_or_default().to_string_lossy())
        })
    });
    Ok(dirs)
}

/// 数据集目录（每病历一子目录）→ 微平均指标 + 汇总诊断（JSON 形状与 legacy 一致）。
pub fn evaluate_dataset(data_dir: &str) -> Result<JsonValue, OrganError> {
    let mut total = Counts::default();
    let mut n_records = 0usize;
    let mut n_warnings = 0usize;
    let mut n_evidence_bad = 0usize;
    for d in sorted_subdirs(data_dir)? {
        let r = evaluate_record(&d.to_string_lossy())?;
        total.merge(&r.counts);
        if !r.parse_warnings.is_empty() {
            n_warnings += 1;
        }
        if !r.evidence_violations.is_empty() {
            n_evidence_bad += 1;
        }
        n_records += 1;
    }
    let (precision, recall, f1) = f1_from_counts(&total);
    let fp_sample: Vec<JsonValue> = total
        .fp_paths
        .iter()
        .take(20)
        .map(|s| JsonValue::str(s.clone()))
        .collect();
    let fn_sample: Vec<JsonValue> = total
        .fn_paths
        .iter()
        .take(20)
        .map(|s| JsonValue::str(s.clone()))
        .collect();
    Ok(JsonValue::obj(vec![
        ("dataset", JsonValue::str(py_path_str(data_dir))),
        ("n_records", JsonValue::Int(n_records as i64)),
        ("precision", JsonValue::Float(precision)),
        ("recall", JsonValue::Float(recall)),
        ("f1", JsonValue::Float(f1)),
        ("tp", JsonValue::Int(total.tp)),
        ("fp", JsonValue::Int(total.fp)),
        ("fn", JsonValue::Int(total.fn_)),
        ("fp_paths_sample", JsonValue::Array(fp_sample)),
        ("fn_paths_sample", JsonValue::Array(fn_sample)),
        (
            "records_with_parse_warnings",
            JsonValue::Int(n_warnings as i64),
        ),
        (
            "records_with_evidence_violations",
            JsonValue::Int(n_evidence_bad as i64),
        ),
    ]))
}

// ================================================================ detect

pub const STATUS_LABEL: [(&str, &str); 3] = [
    ("fail", "不通过"),
    ("need_confirm", "待人工确认"),
    ("pass", "通过"),
];

pub fn status_label(status: &str) -> String {
    STATUS_LABEL
        .iter()
        .find(|(k, _)| *k == status)
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| status.to_string())
}

#[derive(Debug, Clone)]
pub struct DetectRecord {
    pub record_id: String,
    pub findings: Vec<Finding>,
    pub non_pass: Vec<Finding>,
}

/// 解析一份记录并执行全部规则，返回全部结论与非 pass 子集。
pub fn detect_record(engine: &RuleEngine, record_dir: &str) -> Result<DetectRecord, OrganError> {
    let (texts, warnings) = load_part_texts(record_dir);
    let mut card: RecordCard = crate::parsers::parse_texts(&texts);
    card.parse_warnings.splice(0..0, warnings);
    let findings = engine.check(&card, &texts);
    let non_pass: Vec<Finding> = findings
        .iter()
        .filter(|f| f.status != "pass")
        .cloned()
        .collect();
    Ok(DetectRecord {
        record_id: crate::util::py_path_name(record_dir),
        findings,
        non_pass,
    })
}

fn add_count(map: &mut BTreeMap<String, i64>, key: &str) {
    *map.entry(key.to_string()).or_insert(0) += 1;
}

/// 数据集级对账：主缺陷检出率 / 干净误报 / 非预期结论 / 依据关联率。
#[allow(clippy::vec_init_then_push)]
pub fn evaluate_detect(data_dir: &str) -> Result<JsonValue, OrganError> {
    let engine = RuleEngine::builtin()?;
    let records = sorted_subdirs(data_dir)?;
    let mut per_defect: BTreeMap<String, i64> = BTreeMap::new();
    let mut defect_total: BTreeMap<String, i64> = BTreeMap::new();
    let mut details: Vec<JsonValue> = Vec::new();
    let mut clean_fp: Vec<JsonValue> = Vec::new();
    let mut missed_total: Vec<JsonValue> = Vec::new();
    let mut n_records = 0usize;
    let mut n_non_pass_findings = 0usize;
    let mut n_basis_attached = 0usize;
    let mut severity_order: Vec<(String, i64)> = Vec::new();

    for rec_dir in &records {
        let defects_path = rec_dir.join("defects.json");
        if !defects_path.is_file() {
            continue;
        }
        n_records += 1;
        let meta = read_json_file(&defects_path)?;
        let dir_s = rec_dir.to_string_lossy().to_string();
        let result = detect_record(&engine, &dir_s)?;
        let non_pass_json: Vec<JsonValue> = result.non_pass.iter().map(|f| f.to_json()).collect();
        n_non_pass_findings += result.non_pass.len();
        n_basis_attached += result.non_pass.iter().filter(|f| f.basis.is_some()).count();
        for f in &result.non_pass {
            let sev = f.severity.as_str().to_string();
            if let Some(slot) = severity_order.iter_mut().find(|(k, _)| *k == sev) {
                slot.1 += 1;
            } else {
                severity_order.push((sev, 1));
            }
        }

        let mut expected_main: Vec<String> = Vec::new();
        let mut expected_all: Vec<String> = Vec::new();
        if let Some(JsonValue::Array(defects)) = meta.get("defects") {
            for d in defects {
                let did = jstr(d.get("defect_id"), "");
                if !expected_main.contains(&did) {
                    expected_main.push(did.clone());
                }
                if !expected_all.contains(&did) {
                    expected_all.push(did.clone());
                }
                if let Some(JsonValue::Array(also)) = d.get("also_expect") {
                    for x in also {
                        let s = jstr(Some(x), "");
                        if !expected_all.contains(&s) {
                            expected_all.push(s);
                        }
                    }
                }
            }
        }
        let mut got: Vec<String> = Vec::new();
        for f in &result.non_pass {
            if !got.contains(&f.rule_id) {
                got.push(f.rule_id.clone());
            }
        }
        let record_id = jstr(meta.get("record_id"), "");
        let mut expected_main_sorted = expected_main.clone();
        expected_main_sorted.sort();
        let mut expected_all_sorted = expected_all.clone();
        expected_all_sorted.sort();

        for defect_id in &expected_main_sorted {
            add_count(&mut defect_total, defect_id);
            if got.contains(defect_id) {
                add_count(&mut per_defect, defect_id);
            } else {
                missed_total.push(JsonValue::obj(vec![
                    ("record_id", JsonValue::str(record_id.clone())),
                    ("defect_id", JsonValue::str(defect_id.clone())),
                ]));
            }
        }

        let clean_pair = crate::util::json_truthy(meta.get("clean_pair"));
        let mut fps: Vec<String> = if !clean_pair {
            got.iter()
                .filter(|r| !expected_all.contains(r))
                .cloned()
                .collect()
        } else {
            got.clone()
        };
        fps.sort();
        for rid in &fps {
            clean_fp.push(JsonValue::obj(vec![
                ("record_id", JsonValue::str(record_id.clone())),
                ("rule_id", JsonValue::str(rid.clone())),
            ]));
        }
        let mut missed: Vec<String> = expected_main_sorted
            .iter()
            .filter(|d| !got.contains(d))
            .cloned()
            .collect();
        missed.sort();
        let mut unexpected: Vec<String> = if !clean_pair {
            got.iter()
                .filter(|r| !expected_all.contains(r))
                .cloned()
                .collect()
        } else {
            got.clone()
        };
        unexpected.sort();
        let opt_also = |d: &JsonValue| -> Vec<String> {
            match d.get("also_expect") {
                Some(JsonValue::Array(items)) => items
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect(),
                _ => Vec::new(),
            }
        };
        let _ = opt_also;
        details.push(JsonValue::obj(vec![
            ("record_id", JsonValue::str(record_id.clone())),
            ("clean_pair", JsonValue::Bool(clean_pair)),
            (
                "expected_main",
                JsonValue::Array(
                    expected_main_sorted
                        .iter()
                        .map(|s| JsonValue::str(s.clone()))
                        .collect(),
                ),
            ),
            (
                "expected_all",
                JsonValue::Array(
                    expected_all_sorted
                        .iter()
                        .map(|s| JsonValue::str(s.clone()))
                        .collect(),
                ),
            ),
            ("detected_non_pass", JsonValue::Array(non_pass_json)),
            (
                "missed",
                JsonValue::Array(missed.iter().map(|s| JsonValue::str(s.clone())).collect()),
            ),
            (
                "unexpected",
                JsonValue::Array(
                    unexpected
                        .iter()
                        .map(|s| JsonValue::str(s.clone()))
                        .collect(),
                ),
            ),
        ]));
    }

    let n_clean = details
        .iter()
        .filter(|d| matches!(d.get("clean_pair"), Some(JsonValue::Bool(true))))
        .count();
    let n_defect = n_records - n_clean;
    let detection_keys: Vec<String> = defect_total.keys().cloned().collect();
    let mut detection_pairs: Vec<(String, JsonValue)> = Vec::new();
    let mut hit = 0i64;
    let mut total = 0i64;
    for k in &detection_keys {
        let t = *defect_total.get(k).unwrap_or(&0);
        let h = *per_defect.get(k).unwrap_or(&0);
        hit += h;
        total += t;
        detection_pairs.push((
            k.clone(),
            JsonValue::Array(vec![JsonValue::Int(h), JsonValue::Int(t)]),
        ));
    }
    let detection_rate = if total != 0 {
        py_round(hit as f64 / total as f64, 4)
    } else {
        0.0
    };
    let severity_distribution: Vec<(String, JsonValue)> = severity_order
        .iter()
        .map(|(k, v)| (k.clone(), JsonValue::Int(*v)))
        .collect();
    let basis_linkage_rate = if n_non_pass_findings != 0 {
        py_round(n_basis_attached as f64 / n_non_pass_findings as f64, 4)
    } else {
        1.0
    };
    let unexpected_findings = details
        .iter()
        .map(|d| {
            d.get("unexpected")
                .and_then(|u| u.as_array())
                .map(|a| a.len())
                .unwrap_or(0)
        })
        .sum::<usize>();

    let mut fields: Vec<(String, JsonValue)> = Vec::new();
    fields.push(("n_records".into(), JsonValue::Int(n_records as i64)));
    fields.push(("n_defect_records".into(), JsonValue::Int(n_defect as i64)));
    fields.push(("n_clean_records".into(), JsonValue::Int(n_clean as i64)));
    fields.push((
        "per_defect_detection".into(),
        JsonValue::obj_owned(detection_pairs),
    ));
    fields.push(("detection_rate".into(), JsonValue::Float(detection_rate)));
    fields.push((
        "detection_rate_note".into(),
        JsonValue::str(
            "主缺陷检出（need_confirm 计入非 pass；C-LAB-02 的 also_expect=C-LAB-01 为可选命中）",
        ),
    ));
    fields.push((
        "clean_false_positives".into(),
        JsonValue::Int(clean_fp.len() as i64),
    ));
    fields.push(("clean_fp_detail".into(), JsonValue::Array(clean_fp)));
    fields.push(("missed_detail".into(), JsonValue::Array(missed_total)));
    fields.push((
        "unexpected_findings".into(),
        JsonValue::Int(unexpected_findings as i64),
    ));
    fields.push((
        "severity_distribution".into(),
        JsonValue::obj_owned(severity_distribution),
    ));
    fields.push((
        "basis_linkage_rate".into(),
        JsonValue::Float(basis_linkage_rate),
    ));
    fields.push((
        "n_non_pass_findings".into(),
        JsonValue::Int(n_non_pass_findings as i64),
    ));
    fields.push(("details".into(), JsonValue::Array(details)));
    Ok(JsonValue::obj_owned(fields))
}

/// `{k: v for k, v in r.items() if k != "details"}` (used by CLI benchmark detect).
pub fn strip_details(result: &JsonValue) -> JsonValue {
    match result {
        JsonValue::Object(pairs) => JsonValue::Object(
            pairs
                .iter()
                .filter(|(k, _)| k != "details")
                .cloned()
                .collect(),
        ),
        other => other.clone(),
    }
}

#[allow(dead_code)]
fn _keep_imports_used(s: &str) -> usize {
    py_splitlines(s).len()
}
