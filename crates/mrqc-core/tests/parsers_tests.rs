//! 解析器测试（port of tests/test_parsers.py）：六部件 ↔ truth 全量对账、告警、证据子串。

use std::path::{Path, PathBuf};

use mrqc_core::eval::{compare_cards, validate_evidence};
use mrqc_core::model::RecordCard;
use mrqc_core::parsers::{
    load_part_texts, parse_record_dir, parse_texts, registered_parts, PartTexts,
};
use organ_core::json::JsonValue;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn samples() -> PathBuf {
    repo_root().join("data/samples")
}
fn paired() -> PathBuf {
    repo_root().join("data/paired")
}
fn record_dirs(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}
fn read_truth(d: &Path) -> JsonValue {
    let text = std::fs::read_to_string(d.join("truth.json")).unwrap();
    organ_core::json::parse(&text).unwrap()
}
fn parse_problems(d: &Path) -> Vec<String> {
    let truth = read_truth(d);
    let card = parse_record_dir(&d.to_string_lossy());
    let counts = compare_cards(&truth, &card.to_json());
    let mut out: Vec<String> = counts
        .fp_paths
        .iter()
        .map(|p| format!("FP {}", p))
        .collect();
    out.extend(counts.fn_paths.iter().map(|p| format!("FN {}", p)));
    out
}

#[test]
fn all_parsers_registered() {
    assert_eq!(registered_parts().len(), 6);
    let mut got = registered_parts();
    got.sort();
    let mut want = vec![
        "入院记录",
        "病程记录",
        "手术记录",
        "出院记录",
        "医嘱单",
        "检验检查报告",
    ];
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn samples_60_parse_equals_truth() {
    let dirs = record_dirs(&samples());
    assert_eq!(dirs.len(), 60);
    let mut bad = Vec::new();
    for d in dirs {
        let problems = parse_problems(&d);
        if !problems.is_empty() {
            bad.push((
                d.file_name().unwrap().to_string_lossy().to_string(),
                problems,
            ));
        }
    }
    assert!(bad.is_empty(), "解析与真值不一致：{:?}", bad);
}

#[test]
fn paired_54_parse_equals_truth() {
    let dirs = record_dirs(&paired());
    assert_eq!(dirs.len(), 54);
    let mut bad = Vec::new();
    for d in dirs {
        let problems = parse_problems(&d);
        if !problems.is_empty() {
            bad.push((
                d.file_name().unwrap().to_string_lossy().to_string(),
                problems,
            ));
        }
    }
    assert!(bad.is_empty(), "解析与真值不一致：{:?}", bad);
}

#[test]
fn clean_samples_have_no_parse_warnings() {
    let mut warned = Vec::new();
    for d in record_dirs(&samples()) {
        let card = parse_record_dir(&d.to_string_lossy());
        if !card.parse_warnings.is_empty() {
            warned.push((d, card.parse_warnings));
        }
    }
    assert!(warned.is_empty(), "干净记录不应有解析告警：{:?}", warned);
}

#[test]
fn cap_samples_no_surgery_misreport() {
    for d in record_dirs(&samples()) {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        if !name.starts_with("cap_") {
            continue;
        }
        let card = parse_record_dir(&d.to_string_lossy());
        assert!(
            !card.parse_warnings.iter().any(|w| w.contains("手术")),
            "{}",
            name
        );
        assert!(
            !load_part_texts(&d.to_string_lossy()).0.contains("手术记录"),
            "{}",
            name
        );
    }
}

#[test]
fn evidence_quotes_verbatim_samples() {
    let mut bad = Vec::new();
    for d in record_dirs(&samples()) {
        let (part_texts, _) = load_part_texts(&d.to_string_lossy());
        let truth = read_truth(&d);
        let mut violations = validate_evidence(&truth, &part_texts);
        violations.extend(validate_evidence(
            &parse_record_dir(&d.to_string_lossy()).to_json(),
            &part_texts,
        ));
        if !violations.is_empty() {
            bad.push((d, violations));
        }
    }
    assert!(bad.is_empty(), "证据摘录不是部件原文逐字子串：{:?}", bad);
}

#[test]
fn evidence_quotes_verbatim_paired() {
    let mut bad = Vec::new();
    for d in record_dirs(&paired()) {
        let (part_texts, _) = load_part_texts(&d.to_string_lossy());
        let card = parse_record_dir(&d.to_string_lossy());
        let violations = validate_evidence(&card.to_json(), &part_texts);
        if !violations.is_empty() {
            bad.push((d, violations));
        }
    }
    assert!(bad.is_empty(), "证据摘录不是部件原文逐字子串：{:?}", bad);
}

#[test]
fn injected_defect_warning_behavior() {
    for d in record_dirs(&paired()) {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        if !name.starts_with("defect_") {
            continue;
        }
        let rest = &name["defect_".len()..];
        let defect_id = rest.rsplit_once('_').unwrap().0;
        let warnings = parse_record_dir(&d.to_string_lossy()).parse_warnings;
        if defect_id == "F-REQ-01" || defect_id == "F-SIGN-01" {
            assert!(!warnings.is_empty(), "{} 注入应触发缺区块告警", defect_id);
        } else {
            let structural: Vec<&String> = warnings
                .iter()
                .filter(|w| {
                    w.contains("缺少区块") || w.contains("缺少条目") || w.contains("未识别")
                })
                .collect();
            assert!(
                structural.is_empty(),
                "{} 不应触发结构性告警：{:?}",
                defect_id,
                structural
            );
        }
    }
}

#[test]
fn detect_part_unknown_file_warning() {
    let tmp = std::env::temp_dir().join(format!("mrqc_unknown_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("mystery.txt"), "天书一份").unwrap();
    let (part_texts, warnings) = load_part_texts(&tmp.to_string_lossy());
    assert!(part_texts.is_empty());
    assert!(warnings.iter().any(|w| w.contains("无法识别部件")));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn duplicate_part_warning() {
    let tmp = std::env::temp_dir().join(format!("mrqc_dup_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let src = samples().join("cap_001");
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) == Some("txt") {
            std::fs::copy(&p, tmp.join(e.file_name())).unwrap();
        }
    }
    std::fs::copy(src.join("admission.txt"), tmp.join("admission_copy.txt")).unwrap();
    let (_, warnings) = load_part_texts(&tmp.to_string_lossy());
    assert!(warnings.iter().any(|w| w.contains("部件重复")));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn missing_required_block_warning() {
    let tmp = std::env::temp_dir().join(format!("mrqc_nocomplaint_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let src = samples().join("cap_001");
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) == Some("txt") {
            std::fs::copy(&p, tmp.join(e.file_name())).unwrap();
        }
    }
    let text = std::fs::read_to_string(tmp.join("admission.txt")).unwrap();
    let kept: Vec<&str> = text
        .lines()
        .filter(|ln| !ln.starts_with("主诉："))
        .collect();
    std::fs::write(tmp.join("admission.txt"), format!("{}\n", kept.join("\n"))).unwrap();
    let card = parse_record_dir(&tmp.to_string_lossy());
    assert!(card.parse_warnings.iter().any(|w| w.contains("主诉")));
    assert_eq!(
        card.patient.name.as_ref().unwrap().value,
        JsonValue::str("唐立新")
    );
    assert_eq!(
        card.diagnoses[0].name.as_ref().unwrap().value,
        JsonValue::str("社区获得性肺炎")
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn orders_routine_lines_not_medications() {
    let card = parse_record_dir(&samples().join("cap_001").to_string_lossy());
    let drugs: Vec<String> = card
        .medications
        .iter()
        .map(|m| match &m.drug_name.as_ref().unwrap().value {
            JsonValue::Str(s) => s.clone(),
            _ => String::new(),
        })
        .collect();
    assert_eq!(
        drugs,
        vec![
            "左氧氟沙星注射液",
            "注射用头孢呋辛钠",
            "盐酸氨溴索注射液",
            "0.9%氯化钠注射液"
        ]
    );
}

#[test]
fn medication_derivation_from_drugs_dict() {
    let card = parse_record_dir(&samples().join("cap_001").to_string_lossy());
    let find = |name: &str| {
        card.medications
            .iter()
            .find(|m| m.drug_name.as_ref().unwrap().value == JsonValue::str(name))
            .unwrap()
    };
    let levo = find("左氧氟沙星注射液");
    assert_eq!(
        levo.is_antibiotic.as_ref().unwrap().value,
        JsonValue::Bool(true)
    );
    assert_eq!(
        levo.antibiotic_level.as_ref().unwrap().value,
        JsonValue::str("限制级")
    );
    let amb = find("盐酸氨溴索注射液");
    assert_eq!(
        amb.is_antibiotic.as_ref().unwrap().value,
        JsonValue::Bool(false)
    );
    assert!(amb.antibiotic_level.is_none());
    assert!(find("0.9%氯化钠注射液").frequency.is_none());
}

#[test]
fn surgery_blood_med_purpose() {
    let mut blood_record: Option<PathBuf> = None;
    for d in record_dirs(&samples()) {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        if !name.starts_with("gallstone_") {
            continue;
        }
        let truth = read_truth(&d);
        if let Some(JsonValue::Array(meds)) = truth.get("medications") {
            if meds.iter().any(|m| {
                m.get("purpose")
                    .map(|p| !matches!(p, JsonValue::Null))
                    .unwrap_or(false)
            }) {
                blood_record = Some(d);
                break;
            }
        }
    }
    let d = blood_record.expect("样例集中应存在用血记录");
    let card = parse_record_dir(&d.to_string_lossy());
    let blood: Vec<_> = card
        .medications
        .iter()
        .filter(|m| m.purpose.is_some())
        .collect();
    assert!(!blood.is_empty());
    assert_eq!(
        blood[0].purpose.as_ref().unwrap().value,
        JsonValue::str("术中用血")
    );
    assert_eq!(
        blood[0].dose_unit.as_ref().unwrap().value,
        JsonValue::str("U")
    );
    assert_eq!(
        blood[0].frequency.as_ref().unwrap().value,
        JsonValue::str("术中一次")
    );
}

#[test]
fn course_timeline_detail_planned_surgery() {
    let card = parse_record_dir(&samples().join("appendicitis_001").to_string_lossy());
    let ev: Vec<_> = card
        .timeline
        .iter()
        .filter(|e| e.event == "术前讨论")
        .collect();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].detail, "腹腔镜阑尾切除术");
}

#[test]
fn timeline_sorted_by_time() {
    let card = parse_record_dir(&samples().join("appendicitis_001").to_string_lossy());
    let times: Vec<String> = card
        .timeline
        .iter()
        .map(|e| match &e.time.as_ref().unwrap().value {
            JsonValue::Str(s) => s.clone(),
            _ => String::new(),
        })
        .collect();
    let mut sorted = times.clone();
    sorted.sort();
    assert_eq!(times, sorted);
}

#[test]
fn surgeon_signature_mismatch_parsed_independently() {
    let mut record: Option<PathBuf> = None;
    for d in record_dirs(&paired()) {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("defect_C-SURG-02_") {
            record = Some(d);
            break;
        }
    }
    let d = record.expect("C-SURG-02 record");
    let card = parse_record_dir(&d.to_string_lossy());
    let surgery = &card.surgeries[0];
    let sig = card.signatures.iter().find(|s| s.role == "术者").unwrap();
    assert_ne!(
        surgery.surgeon.as_ref().unwrap().value,
        sig.name.as_ref().unwrap().value
    );
    let truth = RecordCard::from_json(&read_truth(&d)).unwrap();
    assert_eq!(
        surgery.surgeon.as_ref().unwrap().value,
        truth.surgeries[0].surgeon.as_ref().unwrap().value
    );
    assert_eq!(
        sig.name.as_ref().unwrap().value,
        truth.signatures[1].name.as_ref().unwrap().value
    );
}

#[test]
fn parse_texts_pure_function() {
    let (part_texts, warnings) = load_part_texts(&samples().join("cap_001").to_string_lossy());
    assert!(warnings.is_empty());
    let card = parse_texts(&part_texts);
    assert_eq!(
        card.patient.name.as_ref().unwrap().value,
        JsonValue::str("唐立新")
    );
}

#[test]
fn parse_missing_dir_warning() {
    let missing = record_dirs(&samples())[0].join("no_such_subdir");
    let card = parse_record_dir(&missing.to_string_lossy());
    assert_eq!(card.parse_warnings.len(), 1);
    assert!(card.parse_warnings[0].starts_with("输入目录不存在："));
    let mut empty = PartTexts::new();
    empty.set("x", "y".into());
    assert_eq!(empty.blob(), "y");
}
