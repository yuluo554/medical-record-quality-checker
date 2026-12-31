//! 解析层：六类病历部件 → 病历参数卡（1:1 port of legacy `mrqc.parsers.*`）。

use regex::Regex;
use std::sync::LazyLock;

use crate::knowledge::{classify_drug, is_blood_product};
use crate::model::*;
use crate::util::{
    char_index_of, char_len, jstr, prefix_chars, py_lstrip, py_rstrip, py_splitlines, py_strip,
    slice_chars, slice_chars_from,
};
use organ_core::json::JsonValue;

pub const ADMISSION: &str = "入院记录";
pub const COURSE: &str = "病程记录";
pub const SURGERY: &str = "手术记录";
pub const DISCHARGE: &str = "出院记录";
pub const ORDERS: &str = "医嘱单";
pub const LABS: &str = "检验检查报告";

/// Part processing order = render assembly order (determines card list concatenation order).
pub const PART_ORDER: [&str; 6] = [ADMISSION, COURSE, SURGERY, DISCHARGE, ORDERS, LABS];

static DT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2}").unwrap());
static DT_FULL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A\d{4}-\d{2}-\d{2} \d{2}:\d{2}\z").unwrap());

/// 部件名 → 原文，按 PART_ORDER 排序（mirrors Python ordered dict).
#[derive(Clone, Debug, Default)]
pub struct PartTexts {
    pub items: Vec<(String, String)>,
}

impl PartTexts {
    pub fn new() -> PartTexts {
        PartTexts { items: Vec::new() }
    }
    pub fn set(&mut self, part: &str, text: String) {
        if let Some(slot) = self.items.iter_mut().find(|(k, _)| k == part) {
            slot.1 = text;
        } else {
            self.items.push((part.to_string(), text));
        }
    }
    pub fn get(&self, part: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|(k, _)| k == part)
            .map(|(_, v)| v.as_str())
    }
    pub fn contains(&self, part: &str) -> bool {
        self.items.iter().any(|(k, _)| k == part)
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// Python `"\n".join(part_texts.values())`.
    pub fn blob(&self) -> String {
        self.items
            .iter()
            .map(|(_, v)| v.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn parse_dt_fullmatch(s: &str) -> bool {
    DT_FULL_RE.is_match(s)
}

pub fn match_dt(text: &str) -> Option<String> {
    DT_RE.find(text).map(|m| m.as_str().to_string())
}

fn kv<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{}：", key);
    line.strip_prefix(&prefix)
}

fn part_keywords(part: &str) -> &'static [&'static str] {
    match part {
        ADMISSION => &["入院记录"],
        COURSE => &[
            "首次病程记录",
            "日常病程记录",
            "术前讨论",
            "术后首次病程记录",
            "病程记录",
        ],
        SURGERY => &["手术记录"],
        DISCHARGE => &["出院记录", "出院小结"],
        ORDERS => &["长期医嘱单", "临时医嘱单", "医嘱单"],
        LABS => &["检验检查报告", "检验报告", "检查报告"],
        _ => &[],
    }
}

/// 按标题关键词识别部件归属；无法识别返回 None（计入解析告警）。
pub fn detect_part(text: &str) -> Option<&'static str> {
    let head_full = py_lstrip(text);
    let head = prefix_chars(head_full, 120);
    for part in PART_ORDER {
        for kw in part_keywords(part) {
            if head.starts_with(kw) {
                return Some(part);
            }
            if let Some(idx) = char_index_of(head, kw) {
                if idx < 40 {
                    return Some(part);
                }
            }
        }
    }
    None
}

/// 读取病历部件目录（*.txt），按标题关键词识别部件。返回（部件文本，告警）。
pub fn load_part_texts(input_dir: &str) -> (PartTexts, Vec<String>) {
    let mut warnings: Vec<String> = Vec::new();
    let mut by_part: std::collections::BTreeMap<String, (String, String)> =
        std::collections::BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let path = std::path::Path::new(input_dir);
    if !path.is_dir() {
        return (
            PartTexts::new(),
            vec![format!(
                "输入目录不存在：{}",
                crate::util::py_path_str(input_dir)
            )],
        );
    }
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(path) {
        for entry in rd.flatten() {
            let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
            if !is_file {
                continue;
            }
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let is_txt = if cfg!(windows) {
                name.to_lowercase().ends_with(".txt")
            } else {
                name.ends_with(".txt")
            };
            if is_txt {
                files.push((name, p));
            }
        }
    }
    // sorted(Path.glob(...)): normcase path order (casefold on Windows).
    files.sort_by(|a, b| {
        let ka = a.0.to_lowercase();
        let kb = b.0.to_lowercase();
        ka.cmp(&kb).then_with(|| a.0.cmp(&b.0))
    });
    for (name, p) in files {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).to_string(),
        };
        let part = match detect_part(&text) {
            Some(x) => x,
            None => {
                warnings.push(format!("无法识别部件：{}", name));
                continue;
            }
        };
        if let Some((first_file, _)) = by_part.get(part) {
            warnings.push(format!(
                "部件重复：{}（{} 已识别为 {}）",
                name, first_file, part
            ));
            continue;
        }
        by_part.insert(part.to_string(), (name, text));
        order.push(part.to_string());
    }
    let mut out = PartTexts::new();
    for part in PART_ORDER {
        if let Some((_, text)) = by_part.get(part) {
            out.items.push((part.to_string(), text.clone()));
        }
    }
    (out, warnings)
}

pub fn registered_parts() -> Vec<&'static str> {
    let mut parts: Vec<&'static str> = PART_ORDER.to_vec();
    parts.sort();
    parts
}

// ---------------------------------------------------------------- admission

static NAME_GENDER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"姓名：(\S+)\s+性别：(\S+)").unwrap());
static AGE_DEPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"年龄：(\d+)岁\s+科室：(.+?)\s*\z").unwrap());
static BED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"床号：(\d+)床").unwrap());
static RESIDENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A记录者：(.+?)（住院医师）\z").unwrap());

const ADMISSION_REQUIRED_KEYS: [&str; 15] = [
    "姓名",
    "性别",
    "年龄",
    "科室",
    "床号",
    "入院时间",
    "记录时间",
    "主诉",
    "现病史",
    "既往史",
    "体格检查",
    "辅助检查",
    "入院诊断",
    "诊疗计划",
    "记录者",
];

fn parse_admission(text: &str, card: &mut RecordCard) {
    let p = ADMISSION;
    let lines: Vec<String> = py_splitlines(text)
        .iter()
        .map(|l| py_rstrip(l).to_string())
        .collect();
    let mut found: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut record_time = String::new();
    for ln in &lines {
        if let Some(c) = NAME_GENDER_RE.captures(ln) {
            if kv(ln, "姓名").is_some() {
                let g1 = c.get(1).unwrap().as_str().to_string();
                let g2 = c.get(2).unwrap().as_str().to_string();
                found.insert("姓名".to_string());
                found.insert("性别".to_string());
                card.patient.name = Some(fv_one(
                    JsonValue::str(g1.clone()),
                    p,
                    &format!("姓名：{}", g1),
                ));
                card.patient.gender = Some(fv_one(
                    JsonValue::str(g2.clone()),
                    p,
                    &format!("性别：{}", g2),
                ));
                continue;
            }
        }
        if let Some(c) = AGE_DEPT_RE.captures(ln) {
            if kv(ln, "年龄").is_some() {
                let age_s = c.get(1).unwrap().as_str();
                let age: i64 = age_s.parse().unwrap_or(0);
                let dept = c.get(2).unwrap().as_str().to_string();
                found.insert("年龄".to_string());
                found.insert("科室".to_string());
                card.patient.age = Some(fv_tag(
                    JsonValue::Int(age),
                    "岁",
                    p,
                    &format!("年龄：{}岁", age),
                ));
                card.patient.department = Some(fv_one(
                    JsonValue::str(dept.clone()),
                    p,
                    &format!("科室：{}", dept),
                ));
                continue;
            }
        }
        if let Some(c) = BED_RE.captures(ln) {
            if kv(ln, "床号").is_some() {
                let bed: i64 = c.get(1).unwrap().as_str().parse().unwrap_or(0);
                found.insert("床号".to_string());
                card.patient.bed =
                    Some(fv_one(JsonValue::Int(bed), p, &format!("床号：{}床", bed)));
                continue;
            }
        }
        if let Some(adm_dt) = kv(ln, "入院时间") {
            if parse_dt_fullmatch(adm_dt) {
                found.insert("入院时间".to_string());
                let quote = format!("入院时间：{}", adm_dt);
                let fv = fv_one(JsonValue::str(adm_dt), p, &quote);
                card.patient.admission_date = Some(fv.clone());
                card.timeline.push(TimelineEvent {
                    event: "入院".to_string(),
                    time: Some(fv),
                    source_part: p.to_string(),
                    detail: String::new(),
                });
                continue;
            }
        }
        if let Some(rec_dt) = kv(ln, "记录时间") {
            if parse_dt_fullmatch(rec_dt) {
                found.insert("记录时间".to_string());
                record_time = rec_dt.to_string();
                let fv = fv_one(JsonValue::str(rec_dt), p, &format!("记录时间：{}", rec_dt));
                card.timeline.push(TimelineEvent {
                    event: "入院记录完成".to_string(),
                    time: Some(fv),
                    source_part: p.to_string(),
                    detail: String::new(),
                });
                continue;
            }
        }
        if let Some(dx) = kv(ln, "入院诊断") {
            found.insert("入院诊断".to_string());
            card.diagnoses.push(Diagnosis {
                type_: "入院".to_string(),
                name: Some(fv_one(JsonValue::str(dx), p, &format!("入院诊断：{}", dx))),
                icd10: None,
            });
            continue;
        }
        if let Some(c) = RESIDENT_RE.captures(ln) {
            let name = c.get(1).unwrap().as_str().to_string();
            found.insert("记录者".to_string());
            let date = if !record_time.is_empty() {
                Some(fv_one(
                    JsonValue::str(slice_chars(&record_time, 10)),
                    p,
                    &format!("记录时间：{}", record_time),
                ))
            } else {
                None
            };
            card.signatures.push(Signature {
                role: "住院医师".to_string(),
                name: Some(fv_one(JsonValue::str(name), p, ln)),
                date,
            });
            continue;
        }
        for key in [
            "主诉",
            "现病史",
            "既往史",
            "体格检查",
            "辅助检查",
            "诊疗计划",
        ] {
            if kv(ln, key).is_some() {
                found.insert(key.to_string());
                break;
            }
        }
    }
    for key in ADMISSION_REQUIRED_KEYS {
        if !found.contains(key) {
            card.parse_warnings
                .push(format!("入院记录缺少区块：{}", key));
        }
    }
}

// ---------------------------------------------------------------- course

static PLANNED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"拟施手术：(.+?)；").unwrap());

/// Some(Some(event)) = section mapped to timeline event; Some(None) = section not in timeline;
/// None = not a section title.
fn section_event(title: &str) -> Option<Option<&'static str>> {
    match title {
        "首次病程记录" => Some(Some("首次病程记录")),
        "术前讨论" => Some(Some("术前讨论")),
        "术后首次病程记录" => Some(Some("术后首次病程")),
        "危急值处置记录" => Some(Some("危急值处置")),
        "输血病程记录" => Some(Some("用血审批")),
        "日常病程记录" => Some(None),
        _ => None,
    }
}

fn parse_course(text: &str, card: &mut RecordCard) {
    let p = COURSE;
    let lines: Vec<String> = py_splitlines(text)
        .iter()
        .map(|l| py_rstrip(l).to_string())
        .collect();
    let mut current: Option<String> = None;
    let mut seen_sections: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut i = 0usize;
    while i < lines.len() {
        let ln = &lines[i];
        let stripped = py_strip(ln).to_string();
        if let Some(ev_opt) = section_event(&stripped) {
            current = Some(stripped.clone());
            seen_sections.insert(stripped.clone());
            let time_line = if i + 1 < lines.len() {
                py_strip(&lines[i + 1]).to_string()
            } else {
                String::new()
            };
            if let Some(event) = ev_opt {
                if parse_dt_fullmatch(&time_line) {
                    let quote = format!("{}\n{}", stripped, time_line);
                    let mut detail = String::new();
                    if stripped == "术前讨论" {
                        for ln_j in lines.iter().skip(i + 2) {
                            if let Some(c) = PLANNED_RE.captures(ln_j) {
                                detail = c.get(1).unwrap().as_str().to_string();
                                break;
                            }
                        }
                    }
                    card.timeline.push(TimelineEvent {
                        event: event.to_string(),
                        time: Some(FieldValue {
                            value: JsonValue::str(time_line.clone()),
                            unit: String::new(),
                            confidence: 1.0,
                            evidence: vec![Evidence::new(p, quote)],
                        }),
                        source_part: p.to_string(),
                        detail,
                    });
                } else {
                    card.parse_warnings
                        .push(format!("病程记录 {} 节缺少时间行", stripped));
                }
            }
            i += 2;
            continue;
        }
        if stripped.is_empty() {
            i += 1;
            continue;
        }
        if current.is_none() {
            card.parse_warnings.push(format!(
                "病程记录存在未归属行：{}",
                prefix_chars(&stripped, 40)
            ));
            i += 1;
            continue;
        }
        i += 1;
    }
    if !seen_sections.contains("首次病程记录") {
        card.parse_warnings
            .push("病程记录缺少区块：首次病程记录".to_string());
    }
}

// ---------------------------------------------------------------- surgery

const SURGERY_REQUIRED_KEYS: [&str; 10] = [
    "术前诊断",
    "术后诊断",
    "手术名称",
    "手术开始时间",
    "手术结束时间",
    "麻醉方式",
    "术者",
    "助手",
    "手术经过",
    "切口愈合等级",
];

fn parse_surgery(text: &str, card: &mut RecordCard) {
    let p = SURGERY;
    let mut found: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut start_dt = String::new();
    let mut end_dt = String::new();
    let mut op_name = String::new();
    let mut anesthesia = String::new();
    let mut incision = String::new();
    let mut surgeon = String::new();
    let mut assistant_line = String::new();
    for ln in py_splitlines(text).iter().map(|l| py_rstrip(l).to_string()) {
        if ln.starts_with("术者签名：") && ln.ends_with("（术者）") {
            found.insert("术者签名".to_string());
            let name = ln
                .strip_prefix("术者签名：")
                .unwrap_or("")
                .strip_suffix("（术者）")
                .unwrap_or("")
                .to_string();
            let date = if !start_dt.is_empty() {
                Some(fv_one(
                    JsonValue::str(slice_chars(&start_dt, 10)),
                    p,
                    &format!("手术开始时间：{}", start_dt),
                ))
            } else {
                None
            };
            card.signatures.push(Signature {
                role: "术者".to_string(),
                name: Some(fv_one(JsonValue::str(name), p, &ln)),
                date,
            });
            continue;
        }
        let mut matched: Option<(&str, &str)> = None;
        for key in SURGERY_REQUIRED_KEYS {
            if let Some(v) = kv(&ln, key) {
                matched = Some((key, v));
                break;
            }
        }
        let (key, v) = match matched {
            Some(x) => x,
            None => continue,
        };
        found.insert(key.to_string());
        let v = v.to_string();
        match key {
            "术前诊断" => card.diagnoses.push(Diagnosis {
                type_: "术前".to_string(),
                name: Some(fv_one(
                    JsonValue::str(v.clone()),
                    p,
                    &format!("术前诊断：{}", v),
                )),
                icd10: None,
            }),
            "术后诊断" => card.diagnoses.push(Diagnosis {
                type_: "术后".to_string(),
                name: Some(fv_one(
                    JsonValue::str(v.clone()),
                    p,
                    &format!("术后诊断：{}", v),
                )),
                icd10: None,
            }),
            "手术名称" => op_name = v,
            "手术开始时间" if parse_dt_fullmatch(&v) => start_dt = v,
            "手术结束时间" if parse_dt_fullmatch(&v) => end_dt = v,
            "麻醉方式" => anesthesia = v,
            "术者" => surgeon = v,
            "助手" => assistant_line = ln.clone(),
            "切口愈合等级" => incision = v,
            _ => {}
        }
    }
    let missing: Vec<&str> = SURGERY_REQUIRED_KEYS
        .iter()
        .filter(|k| !found.contains(**k))
        .copied()
        .collect();
    if !found.contains("术者签名") {
        card.parse_warnings
            .push("手术记录缺少区块：术者签名".to_string());
    }
    for key in &missing {
        card.parse_warnings
            .push(format!("手术记录缺少区块：{}", key));
    }
    if !missing.is_empty() || start_dt.is_empty() || end_dt.is_empty() {
        return;
    }
    let start = crate::util::parse_dt(&start_dt);
    let end = crate::util::parse_dt(&end_dt);
    let (start, end) = match (start, end) {
        (Some(a), Some(b)) => (a, b),
        _ => return,
    };
    let duration = (end.epoch_minutes() - start.epoch_minutes()).div_euclid(1);
    // Python: int((end - start).total_seconds() // 60); both minute precision.
    let assistants_text = assistant_line.strip_prefix("助手：").unwrap_or("");
    let assistants: Vec<FieldValue> = assistants_text
        .split('、')
        .map(|a| fv_one(JsonValue::str(a), p, &assistant_line))
        .collect();
    card.surgeries.push(Surgery {
        name: Some(fv_one(
            JsonValue::str(op_name.clone()),
            p,
            &format!("手术名称：{}", op_name),
        )),
        start_time: Some(fv_one(
            JsonValue::str(start_dt.clone()),
            p,
            &format!("手术开始时间：{}", start_dt),
        )),
        duration_min: Some(fv_tag(
            JsonValue::Int(duration),
            "分钟",
            p,
            &format!("手术结束时间：{}", end_dt),
        )),
        surgeon: Some(fv_one(
            JsonValue::str(surgeon.clone()),
            p,
            &format!("术者：{}", surgeon),
        )),
        assistants,
        anesthesia: Some(fv_one(
            JsonValue::str(anesthesia.clone()),
            p,
            &format!("麻醉方式：{}", anesthesia),
        )),
        incision_healing: Some(fv_one(
            JsonValue::str(incision.clone()),
            p,
            &format!("切口愈合等级：{}", incision),
        )),
    });
    card.timeline.push(TimelineEvent {
        event: "手术".to_string(),
        time: Some(fv_one(
            JsonValue::str(start_dt.clone()),
            p,
            &format!("手术开始时间：{}", start_dt),
        )),
        source_part: p.to_string(),
        detail: String::new(),
    });
}

// ---------------------------------------------------------------- discharge

const DISCHARGE_REQUIRED_KEYS: [&str; 9] = [
    "姓名",
    "入院时间",
    "出院时间",
    "住院天数",
    "入院诊断",
    "出院诊断",
    "诊疗经过",
    "出院医嘱",
    "记录者",
];

fn parse_discharge(text: &str, card: &mut RecordCard) {
    let p = DISCHARGE;
    let mut found: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut discharge_dt = String::new();
    for ln in py_splitlines(text).iter().map(|l| py_rstrip(l).to_string()) {
        if ln.starts_with("上级审签：") && ln.ends_with("（主治医师）") {
            found.insert("上级审签".to_string());
            let name = ln
                .strip_prefix("上级审签：")
                .unwrap_or("")
                .strip_suffix("（主治医师）")
                .unwrap_or("")
                .to_string();
            let date = if !discharge_dt.is_empty() {
                Some(fv_one(
                    JsonValue::str(slice_chars(&discharge_dt, 10)),
                    p,
                    &format!("出院时间：{}", discharge_dt),
                ))
            } else {
                None
            };
            card.signatures.push(Signature {
                role: "主治医师".to_string(),
                name: Some(fv_one(JsonValue::str(name), p, &ln)),
                date,
            });
            continue;
        }
        let mut matched: Option<(&str, &str)> = None;
        for key in DISCHARGE_REQUIRED_KEYS {
            if let Some(v) = kv(&ln, key) {
                matched = Some((key, v));
                break;
            }
        }
        let (key, v) = match matched {
            Some(x) => x,
            None => continue,
        };
        found.insert(key.to_string());
        let v = v.to_string();
        if key == "出院时间" && parse_dt_fullmatch(&v) {
            discharge_dt = v.clone();
            let fv = fv_one(JsonValue::str(v.clone()), p, &format!("出院时间：{}", v));
            card.patient.discharge_date = Some(fv.clone());
            card.timeline.push(TimelineEvent {
                event: "出院".to_string(),
                time: Some(fv),
                source_part: p.to_string(),
                detail: String::new(),
            });
        } else if key == "住院天数" {
            let days = if let Some(idx) = v.find('天') {
                &v[..idx]
            } else {
                ""
            };
            if !days.is_empty() && days.chars().all(|c| c.is_ascii_digit()) {
                let n: i64 = days.parse().unwrap_or(0);
                card.patient.hospital_days = Some(fv_tag(
                    JsonValue::Int(n),
                    "天",
                    p,
                    &format!("住院天数：{}天", days),
                ));
            }
        } else if key == "出院诊断" {
            card.diagnoses.push(Diagnosis {
                type_: "出院".to_string(),
                name: Some(fv_one(
                    JsonValue::str(v.clone()),
                    p,
                    &format!("出院诊断：{}", v),
                )),
                icd10: None,
            });
        }
    }
    let missing: Vec<&str> = DISCHARGE_REQUIRED_KEYS
        .iter()
        .filter(|k| !found.contains(**k))
        .copied()
        .collect();
    if !found.contains("上级审签") {
        card.parse_warnings
            .push("出院记录缺少区块：上级审签".to_string());
    }
    for key in &missing {
        card.parse_warnings
            .push(format!("出院记录缺少区块：{}", key));
    }
}

// ---------------------------------------------------------------- orders

static DOSE_UNIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(\d+(?:\.\d+)?)(\S+)\z").unwrap());
static SEG_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());
static ROUTINE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"护理|禁食|饮食").unwrap());

fn parse_order_content(content: &str) -> Option<(String, String, String, String, String)> {
    let tokens: Vec<&str> = content.split(' ').collect();
    if tokens.len() != 3 && tokens.len() != 4 {
        return None;
    }
    let c = DOSE_UNIT_RE.captures(tokens[1])?;
    let dose = c.get(1)?.as_str().to_string();
    let unit = c.get(2)?.as_str().to_string();
    if unit.is_empty() {
        return None;
    }
    let freq = if tokens.len() == 4 {
        tokens[3].to_string()
    } else {
        String::new()
    };
    Some((
        tokens[0].to_string(),
        dose,
        unit,
        tokens[2].to_string(),
        freq,
    ))
}

fn parse_orders(text: &str, card: &mut RecordCard) {
    let p = ORDERS;
    let mut found: std::collections::HashSet<String> = std::collections::HashSet::new();
    for ln in py_splitlines(text).iter().map(|l| py_rstrip(l).to_string()) {
        if ln.starts_with("长期医嘱单") {
            found.insert("长期医嘱单".to_string());
            continue;
        }
        if ln.starts_with("临时医嘱单") {
            found.insert("临时医嘱单".to_string());
            continue;
        }
        let segs: Vec<&str> = SEG_SPLIT_RE.split(&ln).collect();
        if segs.is_empty() || !parse_dt_fullmatch(segs[0]) {
            continue;
        }
        if segs.len() < 3 {
            card.parse_warnings.push(format!("医嘱单未识别行：{}", ln));
            continue;
        }
        let content = segs[1];
        let parsed = match parse_order_content(content) {
            Some(x) => x,
            None => {
                if ROUTINE_RE.is_match(content) {
                    continue;
                }
                card.parse_warnings.push(format!("医嘱单未识别行：{}", ln));
                continue;
            }
        };
        let (drug, dose, dose_unit, route, freq) = parsed;
        let stop = if segs.len() >= 5 && parse_dt_fullmatch(segs[3]) {
            Some(segs[3].to_string())
        } else {
            None
        };
        let derived = classify_drug(&drug);
        card.medications.push(MedicationOrder {
            drug_name: Some(fv_one(JsonValue::str(drug.clone()), p, &ln)),
            dose: Some(fv_one(JsonValue::str(dose), p, &ln)),
            dose_unit: Some(fv_one(JsonValue::str(dose_unit), p, &ln)),
            route: Some(fv_one(JsonValue::str(route), p, &ln)),
            frequency: if !freq.is_empty() {
                Some(fv_one(JsonValue::str(freq), p, &ln))
            } else {
                None
            },
            start_time: Some(fv_one(JsonValue::str(segs[0]), p, &ln)),
            stop_time: stop.map(|s| fv_one(JsonValue::str(s), p, &ln)),
            is_antibiotic: Some(fv_one(JsonValue::Bool(derived.0), p, &ln)),
            antibiotic_level: if !derived.1.is_empty() {
                Some(fv_one(JsonValue::str(derived.1), p, &ln))
            } else {
                None
            },
            purpose: if is_blood_product(&drug) {
                Some(fv_one(JsonValue::str("术中用血"), p, &ln))
            } else {
                None
            },
        });
    }
    for key in ["长期医嘱单", "临时医嘱单"] {
        if !found.contains(key) {
            card.parse_warnings.push(format!("医嘱单缺少区块：{}", key));
        }
    }
}

// ---------------------------------------------------------------- labs

static CATEGORY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A【(.+?)】\z").unwrap());
static ITEM_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A(?P<item>.+?) (?P<value>\d+(?:\.\d+)?) (?P<unit>\S+) (?P<flag>↑|↓|正常)（(?P<crit>危急值，)?参考范围 (?P<ref>[^）]+)）\z",
    )
    .unwrap()
});

fn parse_labs(text: &str, card: &mut RecordCard) {
    let p = LABS;
    let mut category = String::new();
    let mut report_time = String::new();
    let mut report_time_line = String::new();
    let mut item_count = 0usize;
    for ln in py_splitlines(text).iter().map(|l| py_rstrip(l).to_string()) {
        if py_strip(&ln).is_empty() || ln.starts_with("检验检查报告") {
            continue;
        }
        if let Some(c) = CATEGORY_RE.captures(py_strip(&ln)) {
            category = c.get(1).unwrap().as_str().to_string();
            report_time = String::new();
            continue;
        }
        if let Some(rt) = ln.strip_prefix("报告时间：") {
            if parse_dt_fullmatch(rt) {
                report_time = rt.to_string();
                report_time_line = ln.clone();
                continue;
            }
        }
        if ln.starts_with("检查所见：") {
            if report_time.is_empty() {
                card.parse_warnings.push(format!(
                    "检验检查报告 {} 条目缺少报告时间",
                    if category.is_empty() { "?" } else { &category }
                ));
            }
            let vt = ln.strip_prefix("检查所见：").unwrap_or("");
            card.labs.push(LabResult {
                item_name: Some(fv_conf(JsonValue::str(category.clone()), 0.6, p, &ln)),
                value: None,
                value_text: Some(fv_one(JsonValue::str(vt), p, &ln)),
                unit: None,
                abnormal_flag: None,
                is_critical: None,
                report_time: if !report_time.is_empty() {
                    Some(fv_one(
                        JsonValue::str(report_time.clone()),
                        p,
                        &report_time_line,
                    ))
                } else {
                    None
                },
            });
            item_count += 1;
            continue;
        }
        if let Some(c) = ITEM_RE.captures(&ln) {
            if report_time.is_empty() {
                card.parse_warnings.push(format!(
                    "检验检查报告 {} 条目缺少报告时间",
                    if category.is_empty() { "?" } else { &category }
                ));
            }
            let item = c.name("item").unwrap().as_str().to_string();
            let value = c.name("value").unwrap().as_str().to_string();
            let unit = c.name("unit").unwrap().as_str().to_string();
            let flag = c.name("flag").unwrap().as_str().to_string();
            let crit = c.name("crit").map(|m| m.as_str()).unwrap_or("");
            card.labs.push(LabResult {
                item_name: Some(fv_one(JsonValue::str(item), p, &ln)),
                value: Some(fv_one(JsonValue::str(value), p, &ln)),
                unit: Some(fv_one(JsonValue::str(unit), p, &ln)),
                abnormal_flag: Some(fv_one(JsonValue::str(flag), p, &ln)),
                is_critical: Some(fv_one(JsonValue::Bool(crit == "危急值，"), p, &ln)),
                value_text: None,
                report_time: if !report_time.is_empty() {
                    Some(fv_one(
                        JsonValue::str(report_time.clone()),
                        p,
                        &report_time_line,
                    ))
                } else {
                    None
                },
            });
            item_count += 1;
            continue;
        }
        card.parse_warnings
            .push(format!("检验检查报告未识别行：{}", ln));
    }
    if item_count == 0 {
        card.parse_warnings.push("检验检查报告缺少条目".to_string());
    }
}

// ---------------------------------------------------------------- orchestration

pub fn parse_texts(part_texts: &PartTexts) -> RecordCard {
    let mut card = RecordCard::default();
    for part in PART_ORDER {
        let text = match part_texts.get(part) {
            Some(t) => t,
            None => continue,
        };
        match part {
            ADMISSION => parse_admission(text, &mut card),
            COURSE => parse_course(text, &mut card),
            SURGERY => parse_surgery(text, &mut card),
            DISCHARGE => parse_discharge(text, &mut card),
            ORDERS => parse_orders(text, &mut card),
            LABS => parse_labs(text, &mut card),
            _ => card.parse_warnings.push(format!("{} 解析器未注册", part)),
        }
    }
    // 时间轴按时间升序（value 为 "YYYY-MM-DD HH:MM"，字典序即时间序；与渲染真值同口径）
    card.timeline.sort_by(|a, b| {
        let ka = a
            .time
            .as_ref()
            .and_then(|t| t.value.as_str())
            .unwrap_or("")
            .to_string();
        let kb = b
            .time
            .as_ref()
            .and_then(|t| t.value.as_str())
            .unwrap_or("")
            .to_string();
        ka.cmp(&kb).then_with(|| a.event.cmp(&b.event))
    });
    card
}

pub fn parse_record_dir(input_dir: &str) -> RecordCard {
    let (part_texts, warnings) = load_part_texts(input_dir);
    let mut card = parse_texts(&part_texts);
    card.parse_warnings.splice(0..0, warnings);
    card
}

// silence unused-import warnings for helpers used conditionally
#[allow(dead_code)]
fn _unused(s: &str) -> usize {
    char_len(s) + slice_chars_from(s, 0).len() + jstr(None, "").len()
}
