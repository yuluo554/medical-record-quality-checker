//! 规则层：依据模型、结论模型、规则加载（无依据拒载）与七类 check_type 确定性检查。

use organ_core::exit::OrganError;
use organ_core::json::JsonValue;
use organ_core::num::py_format_fixed;

use crate::knowledge::RULE_FILES;
use crate::model::{
    fv_value, Evidence, FieldValue, MedicationOrder, RecordCard, Signature, Surgery, TimelineEvent,
};
use crate::parsers::PartTexts;
use crate::util::{
    jf64_or, ji64, json_truthy, py_eq, py_gt, py_lt, py_splitlines, py_strip, pystr, truthy_str,
};

pub const CHECK_TYPES: [&str; 7] = [
    "required_field",
    "timeliness",
    "cross_consistency",
    "medication_logic",
    "lab_logic",
    "signature_format",
    "timeline_logic",
];

pub const CHANNELS: [&str; 2] = ["formal", "integrity"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
    NeedConfirm,
}

impl Severity {
    pub fn parse(s: &str) -> Option<Severity> {
        match s {
            "LOW" => Some(Severity::Low),
            "MEDIUM" => Some(Severity::Medium),
            "HIGH" => Some(Severity::High),
            "CRITICAL" => Some(Severity::Critical),
            "NEED_CONFIRM" => Some(Severity::NeedConfirm),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Low => "LOW",
            Severity::Medium => "MEDIUM",
            Severity::High => "HIGH",
            Severity::Critical => "CRITICAL",
            Severity::NeedConfirm => "NEED_CONFIRM",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Severity::Low => "低风险",
            Severity::Medium => "一般风险",
            Severity::High => "较大风险",
            Severity::Critical => "重大风险",
            Severity::NeedConfirm => "待人工确认",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Basis {
    pub document: String,
    pub document_no: String,
    pub clause: String,
    pub quote: String,
    pub status: String,
}

impl Basis {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("document", JsonValue::str(self.document.clone())),
            ("document_no", JsonValue::str(self.document_no.clone())),
            ("clause", JsonValue::str(self.clause.clone())),
            ("quote", JsonValue::str(self.quote.clone())),
            ("status", JsonValue::str(self.status.clone())),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Basis {
        Basis {
            document: crate::util::jstr(d.get("document"), ""),
            document_no: crate::util::jstr(d.get("document_no"), ""),
            clause: crate::util::jstr(d.get("clause"), ""),
            quote: crate::util::jstr(d.get("quote"), ""),
            status: crate::util::jstr(d.get("status"), "已核对"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub type_: String,
    pub severity: Severity,
    pub channel: String,
    pub basis: Basis,
    pub only_if: JsonValue,
    pub params: JsonValue,
    pub suggestion_template: String,
}

fn rule_error(msg: String) -> OrganError {
    OrganError::new(1, "RuleError", msg)
}

fn as_object_or_empty(v: Option<&JsonValue>) -> Option<JsonValue> {
    match v {
        None => Some(JsonValue::obj(vec![])),
        Some(val) => {
            if !val.truthy() {
                Some(JsonValue::obj(vec![]))
            } else if val.as_object().is_some() {
                Some(val.clone())
            } else {
                None
            }
        }
    }
}

impl Rule {
    pub fn from_json(d: &JsonValue) -> Result<Rule, OrganError> {
        let rid = match d.get("id") {
            None => String::new(),
            Some(v) => py_strip(&pystr(v)).to_string(),
        };
        if rid.is_empty() {
            return Err(rule_error("规则缺少 id".to_string()));
        }
        let rtype = match d.get("type") {
            None => String::new(),
            Some(v) => pystr(v),
        };
        if !CHECK_TYPES.contains(&rtype.as_str()) {
            return Err(rule_error(format!(
                "规则 {} 的 check_type 未知：{}",
                rid,
                organ_core::json::py_repr_str(&rtype)
            )));
        }
        let channel = match d.get("channel") {
            None => String::new(),
            Some(v) => pystr(v),
        };
        if !CHANNELS.contains(&channel.as_str()) {
            return Err(rule_error(format!(
                "规则 {} 的 channel 未知：{}",
                rid,
                organ_core::json::py_repr_str(&channel)
            )));
        }
        let sev_val = d.get("severity");
        let sev_str = match sev_val {
            None => "".to_string(),
            Some(v) => pystr(v),
        };
        let severity = match Severity::parse(&sev_str) {
            Some(s) => s,
            None => {
                let repr = match sev_val {
                    None => "None".to_string(),
                    Some(v) => v.py_repr(),
                };
                return Err(rule_error(format!(
                    "规则 {} 的 severity 未知：{}",
                    rid, repr
                )));
            }
        };
        let raw_basis = d.get("basis");
        let basis_ok = match raw_basis {
            Some(b) if b.as_object().is_some() => json_truthy(b.get("document")),
            _ => false,
        };
        if !basis_ok {
            return Err(rule_error(format!(
                "规则 {} 缺少 basis（文号+条款+摘录），拒绝加载",
                rid
            )));
        }
        let basis = Basis::from_json(raw_basis.unwrap());
        let only_if = as_object_or_empty(d.get("only_if"))
            .ok_or_else(|| rule_error(format!("规则 {} 的 only_if/params 必须是对象", rid)))?;
        let params = as_object_or_empty(d.get("params"))
            .ok_or_else(|| rule_error(format!("规则 {} 的 only_if/params 必须是对象", rid)))?;
        let name = match d.get("name") {
            None => String::new(),
            Some(v) => pystr(v),
        };
        let suggestion_template = match d.get("suggestion_template") {
            None => String::new(),
            Some(v) => pystr(v),
        };
        Ok(Rule {
            id: rid,
            name,
            type_: rtype,
            severity,
            channel,
            basis,
            only_if,
            params,
            suggestion_template,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub rule_id: String,
    pub rule_name: String,
    pub severity: Severity,
    pub basis: Option<Basis>,
    pub evidence: Vec<Evidence>,
    pub suggestion: String,
    pub status: String,
}

impl Finding {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("rule_id", JsonValue::str(self.rule_id.clone())),
            ("rule_name", JsonValue::str(self.rule_name.clone())),
            ("severity", JsonValue::str(self.severity.as_str())),
            ("severity_label", JsonValue::str(self.severity.label())),
            (
                "basis",
                match &self.basis {
                    Some(b) => b.to_json(),
                    None => JsonValue::Null,
                },
            ),
            (
                "evidence",
                JsonValue::Array(self.evidence.iter().map(|e| e.to_json()).collect()),
            ),
            ("suggestion", JsonValue::str(self.suggestion.clone())),
            ("status", JsonValue::str(self.status.clone())),
        ])
    }
}

#[derive(Clone, Debug, Default)]
pub struct RuleEngine {
    pub rules: Vec<Rule>,
}

impl RuleEngine {
    pub fn new(rules: Vec<Rule>) -> RuleEngine {
        RuleEngine { rules }
    }

    /// Load rules from the embedded knowledge pack (formal_rules.json + integrity_rules.json,
    /// filename-sorted, same order as legacy `sorted(rules_dir.glob("*.json"))`).
    /// The parsed engine is cached (immutable) and cloned cheaply per call.
    pub fn builtin() -> Result<RuleEngine, OrganError> {
        static CACHE: std::sync::LazyLock<Result<RuleEngine, OrganError>> =
            std::sync::LazyLock::new(|| {
                let mut rules = Vec::new();
                for (_, text) in RULE_FILES {
                    let data =
                        organ_core::json::parse(text).map_err(|e| OrganError::json_error(&e))?;
                    push_rules_from_doc(&data, &mut rules)?;
                }
                Ok(RuleEngine { rules })
            });
        CACHE.clone()
    }

    /// Load rules from a directory on disk (`*.json`, sorted by filename).
    pub fn load_dir(dir: &str) -> Result<RuleEngine, OrganError> {
        let mut rules = Vec::new();
        let path = std::path::Path::new(dir);
        if path.is_dir() {
            let mut files: Vec<std::path::PathBuf> = Vec::new();
            if let Ok(rd) = std::fs::read_dir(path) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_file() && p.extension().and_then(|x| x.to_str()) == Some("json") {
                        files.push(p);
                    }
                }
            }
            files.sort_by(|a, b| {
                let fa = a
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                let fb = b
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                fa.cmp(&fb)
            });
            for p in files {
                let text = std::fs::read_to_string(&p)
                    .map_err(|e| organ_core::io::py_os_error(&p.to_string_lossy(), &e))?;
                let data =
                    organ_core::json::parse(&text).map_err(|e| OrganError::json_error(&e))?;
                push_rules_from_doc(&data, &mut rules)?;
            }
        }
        Ok(RuleEngine { rules })
    }

    fn gate_pass(&self, rule: &Rule, part_texts: &PartTexts) -> bool {
        let keywords = match rule.only_if.get("any_keyword") {
            Some(JsonValue::Array(items)) if !items.is_empty() => items,
            _ => return true,
        };
        let blob = part_texts.blob();
        keywords.iter().any(|k| match k.as_str() {
            Some(s) => blob.contains(s),
            None => false,
        })
    }

    pub fn check(&self, card: &RecordCard, part_texts: &PartTexts) -> Vec<Finding> {
        let mut findings = Vec::new();
        for rule in &self.rules {
            if !self.gate_pass(rule, part_texts) {
                continue;
            }
            let handler: fn(&Rule, &RecordCard, &PartTexts) -> Vec<Finding> =
                match rule.type_.as_str() {
                    "required_field" => check_required_field,
                    "timeliness" => check_timeliness,
                    "cross_consistency" => check_cross_consistency,
                    "medication_logic" => check_medication_logic,
                    "lab_logic" => check_lab_logic,
                    "signature_format" => check_signature_format,
                    "timeline_logic" => check_timeline_logic,
                    _ => unreachable!("check_type validated at load time"),
                };
            findings.extend(handler(rule, card, part_texts));
        }
        findings
    }
}

fn push_rules_from_doc(data: &JsonValue, rules: &mut Vec<Rule>) -> Result<(), OrganError> {
    match data {
        JsonValue::Array(items) => {
            for item in items {
                rules.push(Rule::from_json(item)?);
            }
        }
        JsonValue::Object(_) => {
            if let Some(JsonValue::Array(items)) = data.get("rules") {
                for item in items {
                    rules.push(Rule::from_json(item)?);
                }
            } else {
                rules.push(Rule::from_json(data)?);
            }
        }
        _ => {
            rules.push(Rule::from_json(data)?);
        }
    }
    Ok(())
}

// ================================================================ checks

type Ctx = Vec<(&'static str, String)>;

fn val(fv: &Option<FieldValue>) -> JsonValue {
    fv_value(fv)
}

fn quote(fv: &Option<FieldValue>) -> Option<Evidence> {
    fv.as_ref().and_then(|f| f.evidence.first().cloned())
}

fn truthy_fv(fv: &Option<FieldValue>) -> bool {
    matches!(fv, Some(f) if f.value.truthy())
}

fn fv_is_str(fv: &Option<FieldValue>, s: &str) -> bool {
    matches!(fv, Some(f) if f.value.as_str() == Some(s))
}

/// Python `_val(fv) or ""` as String.
fn eval_str(fv: &Option<FieldValue>) -> String {
    match fv {
        Some(f) if f.value.truthy() => pystr(&f.value),
        _ => String::new(),
    }
}

fn timeline<'a>(card: &'a RecordCard, event: &str) -> Vec<&'a TimelineEvent> {
    card.timeline.iter().filter(|e| e.event == event).collect()
}

fn first_line(text: &str) -> String {
    for ln in py_splitlines(text) {
        if !py_strip(ln).is_empty() {
            return py_strip(ln).to_string();
        }
    }
    String::new()
}

fn fill(template: &str, ctx: &Ctx) -> String {
    let mut out = template.to_string();
    for (key, val) in ctx {
        out = out.replace(&format!("{{{}}}", key), val);
    }
    out
}

fn finding(rule: &Rule, status: &str, evidence: Vec<Option<Evidence>>, ctx: Ctx) -> Finding {
    let mut status = status.to_string();
    let mut severity = rule.severity;
    if status != "pass" && (rule.basis.status != "已核对" || severity == Severity::NeedConfirm) {
        status = "need_confirm".to_string();
        severity = Severity::NeedConfirm;
    }
    Finding {
        rule_id: rule.id.clone(),
        rule_name: rule.name.clone(),
        severity,
        basis: Some(rule.basis.clone()),
        evidence: evidence.into_iter().flatten().collect(),
        suggestion: fill(&rule.suggestion_template, &ctx),
        status,
    }
}

fn verdict(
    rule: &Rule,
    violated: bool,
    evidence: Vec<Option<Evidence>>,
    fail_ctx: Ctx,
    need_confirm: bool,
) -> Finding {
    if !violated {
        let mut f = finding(rule, "pass", evidence, Vec::new());
        f.suggestion = String::new();
        return f;
    }
    let status = if need_confirm { "need_confirm" } else { "fail" };
    finding(rule, status, evidence, fail_ctx)
}

fn pget_str(params: &JsonValue, key: &str) -> String {
    match params.get(key) {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn pget_str_default(params: &JsonValue, key: &str, default: &str) -> String {
    match params.get(key) {
        Some(JsonValue::Str(s)) => s.clone(),
        None => default.to_string(),
        Some(v) => pystr(v),
    }
}

fn params_truthy(params: &JsonValue, key: &str) -> bool {
    json_truthy(params.get(key))
}

// ---------------------------------------------------------------- required_field

fn check_required_field(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Vec<Finding> {
    let p = &rule.params;
    if pget_str(p, "require") == "surgery_record" {
        let dtext = texts.get("出院记录").unwrap_or("");
        let mentions = dtext.contains("手术");
        let has_record = !card.surgeries.is_empty() || texts.contains("手术记录");
        if mentions && !has_record {
            let ev = if !dtext.is_empty() {
                Some(Evidence::new("出院记录", first_line(dtext)))
            } else {
                None
            };
            return vec![verdict(rule, true, vec![ev], vec![], false)];
        }
        return vec![verdict(rule, false, vec![], vec![], false)];
    }
    let part = pget_str(p, "part");
    let blocks: Vec<String> = match p.get("blocks") {
        Some(JsonValue::Array(items)) if !items.is_empty() => items
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => {
            if params_truthy(p, "block") {
                vec![pget_str(p, "block")]
            } else {
                Vec::new()
            }
        }
    };
    if !texts.contains(&part) || blocks.is_empty() {
        return vec![verdict(rule, false, vec![], vec![], false)];
    }
    let missing: Vec<String> = blocks
        .iter()
        .filter(|b| {
            card.parse_warnings
                .contains(&format!("{}缺少区块：{}", part, b))
        })
        .cloned()
        .collect();
    if !missing.is_empty() {
        let ev = Some(Evidence::new(
            part.clone(),
            first_line(texts.get(&part).unwrap_or("")),
        ));
        let ctx = vec![("missing", missing.join("、"))];
        return vec![verdict(rule, true, vec![ev], ctx, false)];
    }
    vec![verdict(rule, false, vec![], vec![], false)]
}

// ---------------------------------------------------------------- timeliness

fn json_or_empty_str(fv: &Option<FieldValue>) -> String {
    eval_str(fv)
}

fn parse_fv_dt(v: &JsonValue) -> Option<crate::util::DateTime> {
    match v {
        JsonValue::Str(s) => crate::util::parse_dt(py_strip(s)),
        _ => None,
    }
}

fn anchor_time(
    rule: &Rule,
    card: &RecordCard,
) -> (Option<crate::util::DateTime>, Option<Evidence>) {
    let p = &rule.params;
    if pget_str(p, "anchor") == "surgery_end" {
        let s = match card.surgeries.first() {
            Some(s) => s,
            None => return (None, None),
        };
        let start = parse_fv_dt(&JsonValue::str(json_or_empty_str(&s.start_time)));
        let duration_val = val(&s.duration_min);
        if start.is_none() || duration_val.is_null() {
            return (None, None);
        }
        let duration = match ji64(Some(&duration_val)) {
            Some(d) => d,
            None => return (None, None),
        };
        let anchor = start.unwrap().add_minutes(duration);
        return (Some(anchor), quote(&s.start_time));
    }
    let anchor_event = pget_str(p, "anchor_event");
    let events = timeline(card, &anchor_event);
    if events.is_empty() || events[0].time.is_none() {
        return (None, None);
    }
    let t = &events[0].time;
    let dt = parse_fv_dt(&JsonValue::str(json_or_empty_str(t)));
    (dt, quote(t))
}

fn check_timeliness(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Vec<Finding> {
    let p = &rule.params;
    let event = pget_str(p, "event");
    let events = timeline(card, &event);
    if events.is_empty() || events[0].time.is_none() {
        return vec![verdict(rule, false, vec![], vec![], false)];
    }
    let (anchor_dt, anchor_ev) = anchor_time(rule, card);
    let done_dt = parse_fv_dt(&JsonValue::str(json_or_empty_str(&events[0].time)));
    if anchor_dt.is_none() || done_dt.is_none() {
        return vec![verdict(rule, false, vec![], vec![], false)];
    }
    let delta_min = crate::util::minutes_between(anchor_dt.unwrap(), done_dt.unwrap());
    let limit_hours = jf64_or(p.get("limit_hours"), 0.0);
    let delta_seconds = (delta_min as f64) * 60.0;
    let violated = delta_seconds > (limit_hours * 60.0) * 60.0;
    let evidence = vec![anchor_ev, quote(&events[0].time)];
    let ctx = vec![("actual_hours", py_format_fixed(delta_seconds / 3600.0, 1))];
    vec![verdict(rule, violated, evidence, ctx, false)]
}

// ---------------------------------------------------------------- cross_consistency

fn compare_diagnosis_medication(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let kws: Vec<String> = match rule.params.get("diagnosis_keywords") {
        Some(JsonValue::Array(items)) => items
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let dx: Vec<_> = card
        .diagnoses
        .iter()
        .filter(|d| d.type_ == "出院" && truthy_fv(&d.name))
        .collect();
    let hit: Vec<_> = dx
        .iter()
        .filter(|d| {
            let name = eval_str(&d.name);
            kws.iter().any(|k| name.contains(k.as_str()))
        })
        .collect();
    if hit.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let has_ab = card.medications.iter().any(|m| truthy_fv(&m.is_antibiotic));
    let mut evidence = vec![quote(&hit[0].name)];
    if !card.medications.is_empty() {
        evidence.push(quote(&card.medications[0].drug_name));
    }
    let ctx = vec![("diag", eval_str(&hit[0].name))];
    verdict(rule, !has_ab, evidence, ctx, false)
}

fn compare_surgery_name_vs_preop(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Finding {
    let disc = timeline(card, "术前讨论");
    if disc.is_empty() || card.surgeries.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let performed = val(&card.surgeries[0].name);
    let planned = disc[0].detail.clone();
    if !performed.truthy() || planned.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let performed_s = pystr(&performed);
    let mut evidence = vec![quote(&card.surgeries[0].name)];
    let course = texts.get("病程记录").unwrap_or("");
    let needle = format!("拟施手术：{}", planned);
    let mut line_ev: Option<Evidence> = None;
    for ln in py_splitlines(course) {
        if ln.contains(&needle) {
            line_ev = Some(Evidence::new("病程记录", py_strip(ln)));
            break;
        }
    }
    evidence.push(line_ev.or_else(|| quote(&disc[0].time)));
    let ctx = vec![
        ("performed", performed_s.clone()),
        ("planned", planned.clone()),
    ];
    verdict(rule, performed_s != planned, evidence, ctx, false)
}

fn compare_surgeon_vs_signature(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let sigs: Vec<&Signature> = card
        .signatures
        .iter()
        .filter(|s| s.role == "术者")
        .collect();
    if sigs.is_empty() || card.surgeries.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let surgeon = val(&card.surgeries[0].surgeon);
    let signed = val(&sigs[0].name);
    if !surgeon.truthy() || !signed.truthy() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let evidence = vec![quote(&card.surgeries[0].surgeon), quote(&sigs[0].name)];
    let ctx = vec![("surgeon", pystr(&surgeon)), ("signed", pystr(&signed))];
    verdict(rule, !py_eq(&surgeon, &signed), evidence, ctx, false)
}

fn compare_med_stop_vs_discharge(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let discharge = val(&card.patient.discharge_date);
    if !discharge.truthy() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let offenders: Vec<&MedicationOrder> = card
        .medications
        .iter()
        .filter(|m| match &m.stop_time {
            Some(f) => f.value.truthy() && py_gt(&f.value, &discharge),
            None => false,
        })
        .collect();
    let mut evidence: Vec<Option<Evidence>> = offenders
        .iter()
        .map(|m| {
            m.stop_time
                .as_ref()
                .and_then(|f| f.evidence.first().cloned())
        })
        .collect();
    evidence.push(quote(&card.patient.discharge_date));
    let mut ctx: Ctx = Vec::new();
    if let Some(m0) = offenders.first() {
        ctx.push(("drug", eval_str(&m0.drug_name)));
        ctx.push(("stop", pystr(&val(&m0.stop_time))));
        ctx.push(("discharge", pystr(&discharge)));
    }
    verdict(rule, !offenders.is_empty(), evidence, ctx, false)
}

fn compare_admission_date_across_parts(
    rule: &Rule,
    card: &RecordCard,
    texts: &PartTexts,
) -> Finding {
    let adm = val(&card.patient.admission_date);
    let dtext = texts.get("出院记录").unwrap_or("");
    if !adm.truthy() || dtext.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let prefix = "入院时间：";
    let lines: Vec<String> = py_splitlines(dtext)
        .iter()
        .filter(|ln| ln.starts_with(prefix))
        .map(|ln| py_strip(ln).to_string())
        .collect();
    if lines.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let adm_s = pystr(&adm);
    let mismatched = lines
        .iter()
        .any(|ln| py_strip(&ln[prefix.len()..]) != adm_s);
    let evidence = vec![
        quote(&card.patient.admission_date),
        Some(Evidence::new("出院记录", lines[0].clone())),
    ];
    let ctx = vec![
        (
            "in_discharge",
            py_strip(&lines[0][prefix.len()..]).to_string(),
        ),
        ("in_admission", adm_s),
    ];
    verdict(rule, mismatched, evidence, ctx, false)
}

fn compare_hospital_days(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let adm = parse_fv_dt(&JsonValue::str(eval_str(&card.patient.admission_date)));
    let dis = parse_fv_dt(&JsonValue::str(eval_str(&card.patient.discharge_date)));
    let days = val(&card.patient.hospital_days);
    if adm.is_none() || dis.is_none() || days.is_null() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let computed = dis.unwrap().date_days() - adm.unwrap().date_days();
    let evidence = vec![
        quote(&card.patient.hospital_days),
        quote(&card.patient.admission_date),
        quote(&card.patient.discharge_date),
    ];
    let violated = !py_eq(&days, &JsonValue::Int(computed));
    let ctx = vec![("days", pystr(&days)), ("computed", computed.to_string())];
    verdict(rule, violated, evidence, ctx, false)
}

fn compare_postop_dx_vs_discharge_dx(
    rule: &Rule,
    card: &RecordCard,
    _texts: &PartTexts,
) -> Finding {
    let post: Vec<_> = card
        .diagnoses
        .iter()
        .filter(|d| d.type_ == "术后" && truthy_fv(&d.name))
        .collect();
    let dis: Vec<_> = card
        .diagnoses
        .iter()
        .filter(|d| d.type_ == "出院" && truthy_fv(&d.name))
        .collect();
    if post.is_empty() || dis.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let same = py_eq(&val(&post[0].name), &val(&dis[0].name));
    let ctx = vec![
        ("postop", eval_str(&post[0].name)),
        ("discharge", eval_str(&dis[0].name)),
    ];
    verdict(
        rule,
        !same,
        vec![quote(&post[0].name), quote(&dis[0].name)],
        ctx,
        true,
    )
}

fn check_cross_consistency(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Vec<Finding> {
    let handler = match pget_str(&rule.params, "compare").as_str() {
        "diagnosis_medication" => compare_diagnosis_medication,
        "surgery_name_vs_preop" => compare_surgery_name_vs_preop,
        "surgeon_vs_operator_signature" => compare_surgeon_vs_signature,
        "med_stop_vs_discharge" => compare_med_stop_vs_discharge,
        "admission_date_across_parts" => compare_admission_date_across_parts,
        "hospital_days_vs_dates" => compare_hospital_days,
        "postop_dx_vs_discharge_dx" => compare_postop_dx_vs_discharge_dx,
        _ => return vec![verdict(rule, false, vec![], vec![], false)],
    };
    vec![handler(rule, card, texts)]
}

// ---------------------------------------------------------------- medication_logic

fn check_special_antibiotic_approval(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Finding {
    let level = pget_str_default(&rule.params, "level", "特殊使用级");
    let specials: Vec<&MedicationOrder> = card
        .medications
        .iter()
        .filter(|m| fv_is_str(&m.antibiotic_level, &level))
        .collect();
    if specials.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let course = texts.get("病程记录").unwrap_or("");
    let kws: Vec<String> = match rule.params.get("approval_keywords") {
        Some(JsonValue::Array(items)) => items
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let approved = kws.iter().any(|k| course.contains(k.as_str()))
        || specials
            .iter()
            .any(|m| truthy_fv(&m.drug_name) && course.contains(&eval_str(&m.drug_name)));
    let evidence: Vec<Option<Evidence>> = specials.iter().map(|m| quote(&m.drug_name)).collect();
    let ctx = vec![("drug", eval_str(&specials[0].drug_name))];
    verdict(rule, !approved, evidence, ctx, false)
}

fn check_blood_approval(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let bloods: Vec<&MedicationOrder> = card
        .medications
        .iter()
        .filter(|m| fv_is_str(&m.purpose, "术中用血"))
        .collect();
    if bloods.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let approvals = timeline(card, "用血审批");
    let has_approval = !approvals.is_empty();
    let mut evidence: Vec<Option<Evidence>> = bloods.iter().map(|m| quote(&m.drug_name)).collect();
    if has_approval {
        evidence.push(quote(&approvals[0].time));
    }
    let ctx = vec![("drug", eval_str(&bloods[0].drug_name))];
    verdict(rule, !has_approval, evidence, ctx, false)
}

fn med_field_present(m: &MedicationOrder, field: &str) -> Option<bool> {
    let exists = match field {
        "drug_name" => m.drug_name.is_some(),
        "dose" => m.dose.is_some(),
        "dose_unit" => m.dose_unit.is_some(),
        "route" => m.route.is_some(),
        "frequency" => m.frequency.is_some(),
        "start_time" => m.start_time.is_some(),
        "stop_time" => m.stop_time.is_some(),
        "is_antibiotic" => m.is_antibiotic.is_some(),
        "antibiotic_level" => m.antibiotic_level.is_some(),
        "purpose" => m.purpose.is_some(),
        _ => return Some(false), // unknown attribute -> getattr(..., None) is None -> missing
    };
    Some(exists)
}

fn check_order_completeness(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let scope = pget_str_default(&rule.params, "scope", "longterm");
    let fields: Vec<String> = match rule.params.get("fields") {
        Some(JsonValue::Array(items)) => items
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let pool: Vec<&MedicationOrder> = card
        .medications
        .iter()
        .filter(|m| {
            if scope == "longterm" {
                m.stop_time.is_some()
            } else {
                m.stop_time.is_none()
            }
        })
        .collect();
    let mut missing: Vec<(&MedicationOrder, Vec<String>)> = Vec::new();
    for m in &pool {
        let absent: Vec<String> = fields
            .iter()
            .filter(|f| !matches!(med_field_present(m, f), Some(true)))
            .cloned()
            .collect();
        if !absent.is_empty() {
            missing.push((m, absent));
        }
    }
    let evidence: Vec<Option<Evidence>> =
        missing.iter().map(|(m, _)| quote(&m.drug_name)).collect();
    let mut ctx: Ctx = Vec::new();
    if let Some((m0, absent0)) = missing.first() {
        ctx.push(("drug", eval_str(&m0.drug_name)));
        // NB: in legacy both keys are emitted; template only uses {drug}/{missing}.
        let absent_key: &'static str = "missing";
        ctx.push((absent_key, absent0.join("、")));
    }
    verdict(rule, !missing.is_empty(), evidence, ctx, false)
}

fn check_antibiotic_level(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let unmarked: Vec<&MedicationOrder> = card
        .medications
        .iter()
        .filter(|m| truthy_fv(&m.is_antibiotic) && !truthy_fv(&m.antibiotic_level))
        .collect();
    let evidence: Vec<Option<Evidence>> = unmarked.iter().map(|m| quote(&m.drug_name)).collect();
    let mut ctx: Ctx = Vec::new();
    if let Some(m0) = unmarked.first() {
        ctx.push(("drug", eval_str(&m0.drug_name)));
    }
    verdict(rule, !unmarked.is_empty(), evidence, ctx, false)
}

fn check_medication_logic(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Vec<Finding> {
    let handler = match pget_str(&rule.params, "check").as_str() {
        "special_antibiotic_approval" => check_special_antibiotic_approval,
        "blood_approval" => check_blood_approval,
        "order_completeness" => check_order_completeness,
        "antibiotic_level_present" => check_antibiotic_level,
        _ => return vec![verdict(rule, false, vec![], vec![], false)],
    };
    vec![handler(rule, card, texts)]
}

// ---------------------------------------------------------------- lab_logic

fn critical_labs(card: &RecordCard) -> Vec<&crate::model::LabResult> {
    card.labs
        .iter()
        .filter(|l| truthy_fv(&l.is_critical))
        .collect()
}

fn check_critical_closed_loop(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Finding {
    let crits = critical_labs(card);
    if crits.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let course = texts.get("病程记录").unwrap_or("");
    let marker = pget_str_default(&rule.params, "handling_marker", "危急值处置");
    let handled = course.contains(&marker);
    let mut evidence: Vec<Option<Evidence>> = Vec::new();
    for l in &crits {
        if let Some(f) = &l.is_critical {
            if let Some(e) = f.evidence.first() {
                evidence.push(Some(e.clone()));
            }
        }
    }
    let ctx = vec![
        ("item", eval_str(&crits[0].item_name)),
        ("value", eval_str(&crits[0].value)),
        ("unit", eval_str(&crits[0].unit)),
    ];
    verdict(rule, !handled, evidence, ctx, false)
}

fn check_critical_item_unaddressed(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Finding {
    let item = pget_str(&rule.params, "item");
    let hits: Vec<&crate::model::LabResult> = card
        .labs
        .iter()
        .filter(|l| fv_is_str(&l.item_name, &item) && truthy_fv(&l.is_critical))
        .collect();
    if hits.is_empty() {
        return verdict(rule, false, vec![], vec![], false);
    }
    let course = texts.get("病程记录").unwrap_or("");
    let mentioned = course.contains(&item);
    let kws: Vec<String> = match rule.params.get("diagnosis_keywords") {
        Some(JsonValue::Array(items)) => items
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let dx_hit = card.diagnoses.iter().any(|d| {
        let name = eval_str(&d.name);
        kws.iter().any(|k| name.contains(k.as_str()))
    });
    let mut evidence: Vec<Option<Evidence>> = Vec::new();
    for l in &hits {
        if let Some(f) = &l.is_critical {
            if let Some(e) = f.evidence.first() {
                evidence.push(Some(e.clone()));
            }
        }
    }
    let ctx = vec![
        ("item", item.clone()),
        ("value", eval_str(&hits[0].value)),
        ("unit", eval_str(&hits[0].unit)),
    ];
    verdict(rule, !mentioned && !dx_hit, evidence, ctx, false)
}

fn check_report_time(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let missing: Vec<&crate::model::LabResult> = card
        .labs
        .iter()
        .filter(|l| l.report_time.is_none())
        .collect();
    let mut evidence: Vec<Option<Evidence>> = Vec::new();
    for l in &missing {
        if let Some(f) = &l.item_name {
            if let Some(e) = f.evidence.first() {
                evidence.push(Some(e.clone()));
            }
        }
    }
    let mut ctx: Ctx = Vec::new();
    if let Some(l0) = missing.first() {
        ctx.push(("item", eval_str(&l0.item_name)));
    }
    verdict(rule, !missing.is_empty(), evidence, ctx, false)
}

fn check_lab_logic(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Vec<Finding> {
    let handler = match pget_str(&rule.params, "check").as_str() {
        "critical_closed_loop" => check_critical_closed_loop,
        "critical_item_unaddressed" => check_critical_item_unaddressed,
        "report_time_present" => check_report_time,
        _ => return vec![verdict(rule, false, vec![], vec![], false)],
    };
    vec![handler(rule, card, texts)]
}

// ---------------------------------------------------------------- signature_format

fn check_required_signatures(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Finding {
    let mut missing_roles: Vec<String> = Vec::new();
    let mut evidence: Vec<Option<Evidence>> = Vec::new();
    if let Some(JsonValue::Array(items)) = rule.params.get("items") {
        for item in items {
            let role = pget_str(item, "role");
            if params_truthy(item, "when_surgery") && card.surgeries.is_empty() {
                continue;
            }
            let require_part = pget_str(item, "require_part");
            if !require_part.is_empty() && !texts.contains(&require_part) {
                continue;
            }
            if !card.signatures.iter().any(|s| s.role == role) {
                if !card.surgeries.is_empty() && role == "术者" {
                    evidence.push(quote(&card.surgeries[0].surgeon));
                } else if role == "主治医师" && quote(&card.patient.discharge_date).is_some() {
                    evidence.push(quote(&card.patient.discharge_date));
                }
                missing_roles.push(role);
            }
        }
    }
    let ctx = vec![("roles", missing_roles.join("、"))];
    verdict(rule, !missing_roles.is_empty(), evidence, ctx, false)
}

fn check_signature_date(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Finding {
    let no_date: Vec<&Signature> = card
        .signatures
        .iter()
        .filter(|s| s.date.is_none())
        .collect();
    let evidence: Vec<Option<Evidence>> = no_date.iter().map(|s| quote(&s.name)).collect();
    let mut ctx: Ctx = Vec::new();
    if !no_date.is_empty() {
        ctx.push((
            "roles",
            no_date
                .iter()
                .map(|s| s.role.clone())
                .collect::<Vec<_>>()
                .join("、"),
        ));
    }
    verdict(rule, !no_date.is_empty(), evidence, ctx, false)
}

fn check_role_present(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Finding {
    let role = pget_str(&rule.params, "role");
    let require_part = pget_str(&rule.params, "require_part");
    if !require_part.is_empty() && !texts.contains(&require_part) {
        return verdict(rule, false, vec![], vec![], false);
    }
    let present = card.signatures.iter().any(|s| s.role == role);
    let mut evidence: Vec<Option<Evidence>> = Vec::new();
    if !present && card.patient.name.is_some() {
        evidence.push(quote(&card.patient.name));
    }
    verdict(rule, !present, evidence, vec![], false)
}

fn check_signature_format(rule: &Rule, card: &RecordCard, texts: &PartTexts) -> Vec<Finding> {
    let handler = match pget_str(&rule.params, "check").as_str() {
        "required_signatures" => check_required_signatures,
        "signature_date_present" => check_signature_date,
        "role_present" => check_role_present,
        _ => return vec![verdict(rule, false, vec![], vec![], false)],
    };
    vec![handler(rule, card, texts)]
}

// ---------------------------------------------------------------- timeline_logic

fn check_timeline_logic(rule: &Rule, card: &RecordCard, _texts: &PartTexts) -> Vec<Finding> {
    let check = pget_str(&rule.params, "check");
    let adm = val(&card.patient.admission_date);
    let dis = val(&card.patient.discharge_date);
    let surgery: Option<&Surgery> = card.surgeries.first();
    match check.as_str() {
        "discharge_after_surgery" => {
            let s = match surgery {
                Some(s) => s,
                None => return vec![verdict(rule, false, vec![], vec![], false)],
            };
            let ev = vec![quote(&card.patient.discharge_date), quote(&s.start_time)];
            let start = val(&s.start_time);
            let ctx = vec![
                ("discharge", truthy_str(Some(&dis))),
                ("surgery", truthy_str(Some(&start))),
            ];
            let violated = dis.truthy() && start.truthy() && py_lt(&dis, &start);
            vec![verdict(rule, violated, ev, ctx, false)]
        }
        "surgery_after_admission" => {
            let s = match surgery {
                Some(s) => s,
                None => return vec![verdict(rule, false, vec![], vec![], false)],
            };
            let ev = vec![quote(&s.start_time), quote(&card.patient.admission_date)];
            let start = val(&s.start_time);
            let ctx = vec![
                ("surgery", truthy_str(Some(&start))),
                ("admission", truthy_str(Some(&adm))),
            ];
            let violated = start.truthy() && adm.truthy() && py_lt(&start, &adm);
            vec![verdict(rule, violated, ev, ctx, false)]
        }
        "preop_before_surgery" => {
            let disc = timeline(card, "术前讨论");
            let s = match surgery {
                Some(s) => s,
                None => return vec![verdict(rule, false, vec![], vec![], false)],
            };
            if disc.is_empty() {
                return vec![verdict(rule, false, vec![], vec![], false)];
            }
            let preop = val(&disc[0].time);
            let start = val(&s.start_time);
            let ev = vec![quote(&disc[0].time), quote(&s.start_time)];
            let ctx = vec![
                ("preop", truthy_str(Some(&preop))),
                ("surgery", truthy_str(Some(&start))),
            ];
            let violated = preop.truthy() && start.truthy() && py_gt(&preop, &start);
            vec![verdict(rule, violated, ev, ctx, false)]
        }
        "first_course_after_admission" => {
            let fc = timeline(card, "首次病程记录");
            if fc.is_empty() {
                return vec![verdict(rule, false, vec![], vec![], false)];
            }
            let t = val(&fc[0].time);
            let ev = vec![quote(&fc[0].time), quote(&card.patient.admission_date)];
            let ctx = vec![
                ("first_course", truthy_str(Some(&t))),
                ("admission", truthy_str(Some(&adm))),
            ];
            let violated = t.truthy() && adm.truthy() && py_lt(&t, &adm);
            vec![verdict(rule, violated, ev, ctx, false)]
        }
        "record_time_after_admission" => {
            let rt = timeline(card, "入院记录完成");
            if rt.is_empty() {
                return vec![verdict(rule, false, vec![], vec![], false)];
            }
            let t = val(&rt[0].time);
            let ev = vec![quote(&rt[0].time), quote(&card.patient.admission_date)];
            let ctx = vec![
                ("record_time", truthy_str(Some(&t))),
                ("admission", truthy_str(Some(&adm))),
            ];
            let violated = t.truthy() && adm.truthy() && py_lt(&t, &adm);
            vec![verdict(rule, violated, ev, ctx, false)]
        }
        "critical_handling_after_report" => {
            let crits = critical_labs(card);
            let handling = timeline(card, "危急值处置");
            if crits.is_empty() || handling.is_empty() {
                return vec![verdict(rule, false, vec![], vec![], false)];
            }
            let reports: Vec<JsonValue> = crits
                .iter()
                .filter(|l| truthy_fv(&l.report_time))
                .map(|l| val(&l.report_time))
                .collect();
            let h = val(&handling[0].time);
            if reports.is_empty() || !h.truthy() {
                return vec![verdict(rule, false, vec![], vec![], false)];
            }
            let violated = reports.iter().any(|r| py_lt(&h, r));
            let mut ev: Vec<Option<Evidence>> = vec![quote(&handling[0].time)];
            for l in &crits {
                if let Some(f) = &l.is_critical {
                    if let Some(e) = f.evidence.first() {
                        ev.push(Some(e.clone()));
                    }
                }
            }
            // Legacy bug (v0.2.0): `min(r for r in reports if h > r)` raises
            // ValueError("min() iterable argument is empty") whenever the
            // violation holds and every report lies after the handling time
            // (e.g. data/samples/cap_007, cap_009). Rust fixes the sign: pick
            // the earliest report that the handling time precedes.
            let report_ctx: JsonValue = if violated {
                let later: Vec<&JsonValue> = reports.iter().filter(|r| py_lt(&h, r)).collect();
                if later.is_empty() {
                    reports[0].clone()
                } else {
                    let mut best = later[0];
                    for r in before_rest(&later) {
                        if py_lt(r, best) {
                            best = r;
                        }
                    }
                    best.clone()
                }
            } else {
                reports[0].clone()
            };
            let ctx = vec![
                ("handling", truthy_str(Some(&h))),
                ("report", pystr(&report_ctx)),
            ];
            vec![verdict(rule, violated, ev, ctx, false)]
        }
        _ => vec![verdict(rule, false, vec![], vec![], false)],
    }
}

fn before_rest<'a, 'b>(items: &'b [&'a JsonValue]) -> &'b [&'a JsonValue] {
    if items.len() > 1 {
        &items[1..]
    } else {
        &[]
    }
}

/// Seven check types dispatched by [`RuleEngine::check`]; kept public for tests/introspection.
pub fn dispatched_check_types() -> Vec<&'static str> {
    CHECK_TYPES.to_vec()
}

/// Helper used by tests to build a FieldValue quickly.
pub fn fv(value: JsonValue) -> FieldValue {
    FieldValue::of(value)
}

#[allow(dead_code)]
fn _unused_helpers(s: &str) -> String {
    let _ = fv_value;
    let _ = RecordCard::default;
    s.to_string()
}
