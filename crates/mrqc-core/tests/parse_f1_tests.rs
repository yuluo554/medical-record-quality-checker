//! parse_f1 指标测试（port of tests/test_parse_f1.py）。

use std::path::{Path, PathBuf};

use mrqc_core::eval::*;
use mrqc_core::model::*;
use mrqc_core::parsers::PartTexts;
use organ_core::json::JsonValue;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn fv(value: JsonValue) -> FieldValue {
    FieldValue::with_evidence(value, "入院记录", "q")
}
fn mini_card() -> RecordCard {
    RecordCard {
        patient: PatientInfo {
            name: Some(fv(JsonValue::str("张三"))),
            age: Some(FieldValue {
                value: JsonValue::Int(54),
                unit: "岁".into(),
                confidence: 1.0,
                evidence: vec![],
            }),
            ..Default::default()
        },
        diagnoses: vec![Diagnosis {
            type_: "入院".into(),
            name: Some(fv(JsonValue::str("社区获得性肺炎"))),
            icd10: Some(fv(JsonValue::str("J18.9"))),
        }],
        ..Default::default()
    }
}

#[test]
fn perfect_match_full_tp() {
    let card = mini_card();
    let j = card.to_json();
    let counts = compare_cards(&j, &j);
    assert!(counts.tp > 0 && counts.fp == 0 && counts.fn_ == 0);
}

#[test]
fn value_mismatch_counts_fn_and_fp() {
    let truth = mini_card();
    let mut parsed = mini_card();
    parsed.patient.name.as_mut().unwrap().value = JsonValue::str("李四");
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert_eq!(counts.fn_, 1);
    assert_eq!(counts.fp, 1);
    assert_eq!(counts.fn_paths, vec!["patient.name"]);
    assert_eq!(counts.fp_paths, vec!["patient.name"]);
}

#[test]
fn both_none_skipped_single_sided_missing_counts() {
    let truth = mini_card();
    let mut parsed = mini_card();
    parsed.patient.age = None;
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert_eq!(counts.fn_paths, vec!["patient.age"]);
    let mut truth2 = mini_card();
    let parsed2 = mini_card();
    truth2.patient.age = None;
    let counts2 = compare_cards(&truth2.to_json(), &parsed2.to_json());
    assert_eq!(counts2.fp_paths, vec!["patient.age"]);
}

#[test]
fn icd10_excluded_from_metric() {
    let truth = mini_card();
    let mut parsed = mini_card();
    parsed.diagnoses[0].icd10 = None;
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert_eq!(counts.fn_ + counts.fp, 0);
}

#[test]
fn labs_text_row_item_name_excluded() {
    let text_row_truth = LabResult {
        item_name: Some(fv(JsonValue::str("胸部CT"))),
        value_text: Some(fv(JsonValue::str("片状影"))),
        ..Default::default()
    };
    let text_row_parsed = LabResult {
        item_name: Some(fv(JsonValue::str("影像"))),
        value_text: Some(fv(JsonValue::str("片状影"))),
        ..Default::default()
    };
    let mut truth = mini_card();
    truth.labs = vec![text_row_truth];
    let mut parsed = mini_card();
    parsed.labs = vec![text_row_parsed];
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert_eq!(counts.fp + counts.fn_, 0);
}

#[test]
fn labs_numeric_row_item_name_counted() {
    let mut truth = mini_card();
    truth.labs = vec![LabResult {
        item_name: Some(fv(JsonValue::str("白细胞计数"))),
        value: Some(fv(JsonValue::str("16.8"))),
        ..Default::default()
    }];
    let mut parsed = mini_card();
    parsed.labs = vec![LabResult {
        item_name: Some(fv(JsonValue::str("白细胞计数"))),
        value: Some(fv(JsonValue::str("17.0"))),
        ..Default::default()
    }];
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert_eq!(counts.fn_paths, vec!["labs[0].value"]);
    assert_eq!(counts.fp_paths, vec!["labs[0].value"]);
}

#[test]
fn list_length_mismatch() {
    let truth = mini_card();
    let mut parsed = mini_card();
    parsed.surgeries.push(Surgery {
        name: Some(fv(JsonValue::str("阑尾切除术"))),
        ..Default::default()
    });
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert!(counts.fp > 0);
    assert!(counts
        .fp_paths
        .iter()
        .all(|p| p.starts_with("surgeries[0].")));
}

#[test]
fn timeline_detail_compared() {
    let mut truth = mini_card();
    truth.timeline = vec![TimelineEvent {
        event: "术前讨论".into(),
        detail: "术式A".into(),
        ..Default::default()
    }];
    let mut parsed = mini_card();
    parsed.timeline = vec![TimelineEvent {
        event: "术前讨论".into(),
        detail: "术式B".into(),
        ..Default::default()
    }];
    let counts = compare_cards(&truth.to_json(), &parsed.to_json());
    assert_eq!(counts.fp_paths, vec!["timeline[0].detail"]);
    assert_eq!(counts.fn_paths, vec!["timeline[0].detail"]);
}

#[test]
fn f1_from_counts_math() {
    let c = Counts {
        tp: 8,
        fp: 1,
        fn_: 1,
        ..Default::default()
    };
    let (p, r, f1) = f1_from_counts(&c);
    assert!((p - 8.0 / 9.0).abs() < 1e-9);
    assert!((r - 8.0 / 9.0).abs() < 1e-9);
    assert!((f1 - 8.0 / 9.0).abs() < 1e-9);
    let (p0, r0, f0) = f1_from_counts(&Counts::default());
    assert_eq!((p0, r0, f0), (0.0, 0.0, 0.0));
}

#[test]
fn validate_evidence_flags_hallucinated_quote() {
    let mut card = RecordCard::default();
    card.patient.name = Some(FieldValue::with_evidence(
        JsonValue::str("张三"),
        "入院记录",
        "姓名：张三根本没这行",
    ));
    let mut texts = PartTexts::new();
    texts.set("入院记录", "入院记录\n姓名：张三\n".to_string());
    let violations = validate_evidence(&card.to_json(), &texts);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("逐字子串"), "{}", violations[0]);
}

#[test]
fn validate_evidence_flags_missing_part() {
    let mut card = RecordCard::default();
    card.patient.name = Some(fv(JsonValue::str("张三")));
    let mut texts = PartTexts::new();
    texts.set("出院记录", "出院记录".to_string());
    let violations = validate_evidence(&card.to_json(), &texts);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("部件不存在"), "{}", violations[0]);
}

#[test]
fn benchmark_end_to_end_on_cap_001() {
    let rec = repo_root().join("data/samples/cap_001");
    let r = evaluate_record(&rec.to_string_lossy()).unwrap();
    assert_eq!(r.f1, 1.0);
    assert!(r.parse_warnings.is_empty());
    assert!(r.evidence_violations.is_empty());
}

#[test]
fn evaluate_dataset_samples_micro_average() {
    let r = evaluate_dataset(&repo_root().join("data/samples").to_string_lossy()).unwrap();
    assert_eq!(r.get("n_records").unwrap().as_i64(), Some(60));
    assert_eq!(r.get("f1").unwrap().as_f64(), Some(1.0));
    assert_eq!(r.get("tp").unwrap().as_i64(), Some(7664));
    assert_eq!(r.get("fp").unwrap().as_i64(), Some(0));
    assert_eq!(r.get("fn").unwrap().as_i64(), Some(0));
    assert_eq!(
        r.get("records_with_evidence_violations").unwrap().as_i64(),
        Some(0)
    );
    assert_eq!(
        r.get("records_with_parse_warnings").unwrap().as_i64(),
        Some(0)
    );
}

#[test]
fn validate_evidence_ignores_parse_warnings_section() {
    let card = RecordCard::default();
    let violations = validate_evidence(&card.to_json(), &PartTexts::new());
    assert!(violations.is_empty());
}
