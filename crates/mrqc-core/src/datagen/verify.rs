//! truth.json 对账：生成器真值 ↔ RecordCard 往返校验 + 证据子串校验 + 数据集盘点。

use std::collections::{BTreeMap, HashMap};

use organ_core::exit::OrganError;
use organ_core::json::{self, py_repr_str, JsonValue};

use crate::datagen::inject::INJECTION_ORDER;
use crate::model::{FieldValue, RecordCard};
use crate::parsers::detect_part;
use crate::util::{json_equal_sorted, jstr, prefix_chars, py_eq, py_path_name};

/// 遍历参数卡全部 FieldValue（含列表内嵌套），产出 (字段路径, 字段)。
pub fn iter_field_values(card: &RecordCard) -> Vec<(String, &FieldValue)> {
    let mut out: Vec<(String, &FieldValue)> = Vec::new();
    let p = &card.patient;
    for (name, fv) in [
        ("name", &p.name),
        ("gender", &p.gender),
        ("age", &p.age),
        ("department", &p.department),
        ("bed", &p.bed),
        ("admission_date", &p.admission_date),
        ("discharge_date", &p.discharge_date),
        ("hospital_days", &p.hospital_days),
    ] {
        if let Some(f) = fv {
            out.push((format!("patient.{}", name), f));
        }
    }
    for (i, d) in card.diagnoses.iter().enumerate() {
        for (name, fv) in [("name", &d.name), ("icd10", &d.icd10)] {
            if let Some(f) = fv {
                out.push((format!("diagnoses[{}].{}", i, name), f));
            }
        }
    }
    for (i, s) in card.surgeries.iter().enumerate() {
        for (name, fv) in [
            ("name", &s.name),
            ("start_time", &s.start_time),
            ("duration_min", &s.duration_min),
            ("surgeon", &s.surgeon),
            ("anesthesia", &s.anesthesia),
            ("incision_healing", &s.incision_healing),
        ] {
            if let Some(f) = fv {
                out.push((format!("surgeries[{}].{}", i, name), f));
            }
        }
        for (j, a) in s.assistants.iter().enumerate() {
            out.push((format!("surgeries[{}].assistants[{}]", i, j), a));
        }
    }
    for (i, m) in card.medications.iter().enumerate() {
        for (name, fv) in [
            ("drug_name", &m.drug_name),
            ("dose", &m.dose),
            ("dose_unit", &m.dose_unit),
            ("route", &m.route),
            ("frequency", &m.frequency),
            ("start_time", &m.start_time),
            ("stop_time", &m.stop_time),
            ("is_antibiotic", &m.is_antibiotic),
            ("antibiotic_level", &m.antibiotic_level),
            ("purpose", &m.purpose),
        ] {
            if let Some(f) = fv {
                out.push((format!("medications[{}].{}", i, name), f));
            }
        }
    }
    for (i, l) in card.labs.iter().enumerate() {
        for (name, fv) in [
            ("item_name", &l.item_name),
            ("value", &l.value),
            ("value_text", &l.value_text),
            ("unit", &l.unit),
            ("abnormal_flag", &l.abnormal_flag),
            ("is_critical", &l.is_critical),
            ("report_time", &l.report_time),
        ] {
            if let Some(f) = fv {
                out.push((format!("labs[{}].{}", i, name), f));
            }
        }
    }
    for (i, ev) in card.timeline.iter().enumerate() {
        if let Some(t) = &ev.time {
            out.push((format!("timeline[{}].time", i), t));
        }
    }
    for (i, sig) in card.signatures.iter().enumerate() {
        for (name, fv) in [("name", &sig.name), ("date", &sig.date)] {
            if let Some(f) = fv {
                out.push((format!("signatures[{}].{}", i, name), f));
            }
        }
    }
    out
}

fn load_parts(
    record_dir: &std::path::Path,
) -> Result<(HashMap<String, String>, Vec<String>), OrganError> {
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(record_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".txt") {
                    files.push((name, p));
                }
            }
        }
    }
    files.sort_by(|a, b| {
        a.0.to_lowercase()
            .cmp(&b.0.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    let mut parts: HashMap<String, String> = HashMap::new();
    let mut unknown: Vec<String> = Vec::new();
    for (name, p) in files {
        let label = p.to_string_lossy().to_string();
        let text = organ_core::io::decode_utf8(
            &std::fs::read(&p).map_err(|e| organ_core::io::py_os_error(&label, &e))?,
        )?;
        match detect_part(&text) {
            None => unknown.push(name),
            Some(part) => {
                parts.insert(part.to_string(), text);
            }
        }
    }
    Ok((parts, unknown))
}

fn list_repr(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| py_repr_str(s)).collect();
    format!("[{}]", parts.join(", "))
}

fn fv_value_json(fv: &Option<FieldValue>) -> JsonValue {
    match fv {
        Some(f) => f.value.clone(),
        None => JsonValue::Null,
    }
}

fn strptime_err(value: &JsonValue) -> String {
    match value {
        JsonValue::Str(s) => format!("time data '{}' does not match format '%Y-%m-%d %H:%M'", s),
        JsonValue::Null => "strptime() argument 1 must be str, not None".to_string(),
        other => format!(
            "strptime() argument 1 must be str, not {}",
            other.type_name()
        ),
    }
}

/// 单份记录对账，返回问题列表（空 = 通过）。
pub fn verify_record_dir(
    record_dir: &std::path::Path,
    expect_defects: bool,
) -> Result<Vec<String>, OrganError> {
    let name = py_path_name(&record_dir.to_string_lossy());
    let mut problems: Vec<String> = Vec::new();
    let truth_path = record_dir.join("truth.json");
    if !truth_path.is_file() {
        return Ok(vec![format!("{}: 缺少 truth.json", name)]);
    }
    let truth_text = std::fs::read_to_string(&truth_path)
        .map_err(|e| organ_core::io::py_os_error(&truth_path.to_string_lossy(), &e))?;
    let truth = json::parse(&truth_text).map_err(|e| OrganError::json_error(&e))?;

    // 1) 参数卡往返
    let card = RecordCard::from_json(&truth)?;
    if !json_equal_sorted(&card.to_json(), &truth) {
        problems.push(format!("{}: truth.json 与 RecordCard 往返不一致", name));
    }

    // 2) 证据子串
    let (parts, unknown) = load_parts(record_dir)?;
    if !unknown.is_empty() {
        problems.push(format!("{}: 部件未识别 {}", name, list_repr(&unknown)));
    }
    for (part, text) in &parts {
        if text.contains('{') && text.contains('}') {
            problems.push(format!("{}: {} 疑似残留模板占位符（{{...}}）", name, part));
        }
    }
    for (path, fv) in iter_field_values(&card) {
        for ev in &fv.evidence {
            if ev.quote.is_empty() {
                problems.push(format!("{}: {} 证据摘录为空", name, path));
            } else if !parts.contains_key(&ev.part) {
                problems.push(format!("{}: {} 证据部件不存在：{}", name, path, ev.part));
            } else if !parts
                .get(&ev.part)
                .map(|t| t.contains(&ev.quote))
                .unwrap_or(false)
            {
                problems.push(format!(
                    "{}: {} 证据摘录不是 {} 原文子串：{}",
                    name,
                    path,
                    ev.part,
                    py_repr_str(prefix_chars(&ev.quote, 40))
                ));
            }
        }
    }

    // 3) 日期与住院天数一致性
    let adm = fv_value_json(&card.patient.admission_date);
    let dis = fv_value_json(&card.patient.discharge_date);
    let days = fv_value_json(&card.patient.hospital_days);
    let a = match &adm {
        JsonValue::Str(s) => crate::util::parse_dt(s),
        _ => None,
    };
    let d = match &dis {
        JsonValue::Str(s) => crate::util::parse_dt(s),
        _ => None,
    };
    match (a, d) {
        (Some(a), Some(d)) => {
            if d < a {
                problems.push(format!("{}: 出院时间早于入院时间", name));
            }
            let diff = d.date_days() - a.date_days();
            if !py_eq(&days, &JsonValue::Int(diff)) {
                // Python %r for an int == %d; JsonValue::Int.py_repr yields digits.
                problems.push(format!(
                    "{}: 住院天数 {} 与日期差 {} 不一致",
                    name,
                    days.py_repr(),
                    diff
                ));
            }
            for (i, ev) in card.timeline.iter().enumerate() {
                if let Some(t) = &ev.time {
                    if ev.event == "入院" || ev.event == "出院" {
                        let want = if ev.event == "入院" { &adm } else { &dis };
                        if !py_eq(&t.value, want) {
                            problems.push(format!(
                                "{}: timeline[{}] {} 时间与患者信息不一致",
                                name, i, ev.event
                            ));
                        }
                    }
                }
            }
        }
        (a_opt, _d_opt) => {
            let (bad, msg) = if a_opt.is_none() {
                (&adm, strptime_err(&adm))
            } else {
                (&dis, strptime_err(&dis))
            };
            let _ = bad;
            problems.push(format!("{}: 日期解析失败 {}", name, msg));
        }
    }

    // 4) paired 集：defects.json 结构与缺陷 ID 合法性
    let defects_path = record_dir.join("defects.json");
    if defects_path.is_file() || expect_defects {
        if !defects_path.is_file() {
            problems.push(format!("{}: 配对集缺少 defects.json", name));
        } else {
            let text = std::fs::read_to_string(&defects_path)
                .map_err(|e| organ_core::io::py_os_error(&defects_path.to_string_lossy(), &e))?;
            let defects = json::parse(&text).map_err(|e| OrganError::json_error(&e))?;
            if let Some(JsonValue::Array(items)) = defects.get("defects") {
                for item in items {
                    let did = jstr(item.get("defect_id"), "");
                    if !INJECTION_ORDER.contains(&did.as_str()) {
                        let repr = item
                            .get("defect_id")
                            .map(|v| v.py_repr())
                            .unwrap_or_else(|| "None".to_string());
                        problems.push(format!(
                            "{}: defects.json 出现对照表之外的缺陷 ID：{}",
                            name, repr
                        ));
                    }
                }
            }
        }
    }
    Ok(problems)
}

#[derive(Debug, Clone)]
pub struct VerifyResult {
    pub dataset: String,
    pub records: usize,
    pub clean: usize,
    pub defect_counts: BTreeMap<String, usize>,
    pub problems: Vec<String>,
}

/// 对一个数据集目录全量对账，返回汇总（含按缺陷 ID 的配额盘点）。
pub fn verify_dataset(dataset_dir: &str) -> Result<VerifyResult, OrganError> {
    let dir = std::path::Path::new(dataset_dir);
    let mut record_dirs: Vec<std::path::PathBuf> = Vec::new();
    if dir.is_dir() {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    record_dirs.push(p);
                }
            }
        }
    }
    record_dirs.sort_by(|a, b| {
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
        na.cmp(&nb)
    });
    let mut problems: Vec<String> = Vec::new();
    let mut defect_counts: BTreeMap<String, usize> = BTreeMap::new();
    for did in INJECTION_ORDER {
        defect_counts.insert(did.to_string(), 0);
    }
    let mut clean = 0usize;
    for rd in &record_dirs {
        let probs = verify_record_dir(rd, false)?;
        problems.extend(probs);
        let dp = rd.join("defects.json");
        if dp.is_file() {
            let text = std::fs::read_to_string(&dp)
                .map_err(|e| organ_core::io::py_os_error(&dp.to_string_lossy(), &e))?;
            let defects = json::parse(&text).map_err(|e| OrganError::json_error(&e))?;
            let items = defects
                .get("defects")
                .and_then(|d| d.as_array())
                .unwrap_or(&[]);
            if items.is_empty() {
                clean += 1;
            }
            for item in items {
                let did = jstr(item.get("defect_id"), "");
                if let Some(slot) = defect_counts.get_mut(&did) {
                    *slot += 1;
                }
            }
        }
    }
    let defect_counts: BTreeMap<String, usize> =
        defect_counts.into_iter().filter(|(_, v)| *v > 0).collect();
    Ok(VerifyResult {
        dataset: crate::util::py_path_str(dataset_dir),
        records: record_dirs.len(),
        clean,
        defect_counts,
        problems,
    })
}
