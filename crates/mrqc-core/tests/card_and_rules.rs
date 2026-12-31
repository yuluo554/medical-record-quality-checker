//! 病历参数卡契约 + 规则层测试（port of tests/test_card.py, tests/test_rules.py).

use mrqc_core::model::*;
use mrqc_core::parsers::PartTexts;
use mrqc_core::rules::*;
use organ_core::json::JsonValue;

fn rule_dict() -> JsonValue {
    JsonValue::obj(vec![
        ("id", JsonValue::str("C-DIAG-01")),
        ("name", JsonValue::str("出院诊断与用药医嘱匹配")),
        ("type", JsonValue::str("cross_consistency")),
        ("severity", JsonValue::str("HIGH")),
        ("channel", JsonValue::str("integrity")),
        (
            "basis",
            JsonValue::obj(vec![
                ("document", JsonValue::str("医疗质量安全核心制度要点")),
                ("document_no", JsonValue::str("国卫医发〔2018〕8号")),
                ("clause", JsonValue::str("病历管理制度")),
                (
                    "quote",
                    JsonValue::str("客观、真实、准确、及时、完整、规范"),
                ),
                ("status", JsonValue::str("已核对")),
            ]),
        ),
        (
            "only_if",
            JsonValue::obj(vec![(
                "any_keyword",
                JsonValue::Array(vec![JsonValue::str("出院记录")]),
            )]),
        ),
        ("params", JsonValue::obj(vec![])),
        (
            "suggestion_template",
            JsonValue::str("请核对出院诊断与用药。"),
        ),
    ])
}

fn with_override(base: JsonValue, key: &str, value: JsonValue) -> JsonValue {
    let mut b = base;
    b.set(key, value);
    b
}

#[test]
fn field_value_confidence_bounds() {
    assert!(FieldValue::new(JsonValue::Int(1), "", 1.5, vec![]).is_err());
    let err = FieldValue::new(JsonValue::Int(1), "", -0.1, vec![]).unwrap_err();
    assert_eq!(err.message, "confidence 必须在 [0, 1] 内，收到 -0.1");
    let fv = FieldValue::new(JsonValue::str("张三"), "", 0.0, vec![]).unwrap();
    assert_eq!(fv.confidence, 0.0);
}

#[test]
fn record_card_roundtrip() {
    let card = RecordCard {
        patient: PatientInfo {
            name: Some(FieldValue::with_evidence(
                JsonValue::str("张三"),
                "入院记录",
                "姓名：张三",
            )),
            age: Some(FieldValue {
                value: JsonValue::Int(45),
                unit: "岁".into(),
                confidence: 1.0,
                evidence: vec![],
            }),
            ..Default::default()
        },
        diagnoses: vec![Diagnosis {
            type_: "出院".into(),
            name: Some(FieldValue::of(JsonValue::str("急性阑尾炎"))),
            icd10: None,
        }],
        surgeries: vec![Surgery {
            name: Some(FieldValue::of(JsonValue::str("腹腔镜阑尾切除术"))),
            surgeon: Some(FieldValue::of(JsonValue::str("李四"))),
            ..Default::default()
        }],
        medications: vec![MedicationOrder {
            drug_name: Some(FieldValue::of(JsonValue::str("头孢呋辛钠"))),
            is_antibiotic: Some(FieldValue::of(JsonValue::Bool(true))),
            antibiotic_level: Some(FieldValue::of(JsonValue::str("非限制使用级"))),
            ..Default::default()
        }],
        parse_warnings: vec!["无法识别部件：foo.txt".into()],
        ..Default::default()
    };
    let json = card.to_json();
    let restored = RecordCard::from_json(&json).unwrap();
    assert_eq!(restored, card);
    assert_eq!(
        restored.patient.name.as_ref().unwrap().evidence[0].quote,
        "姓名：张三"
    );
    assert_eq!(
        restored.medications[0]
            .is_antibiotic
            .as_ref()
            .unwrap()
            .value,
        JsonValue::Bool(true)
    );
    assert_eq!(
        restored.parse_warnings,
        vec!["无法识别部件：foo.txt".to_string()]
    );
}

#[test]
fn empty_card_roundtrip() {
    let card = RecordCard::default();
    let d = card.to_json();
    let restored = RecordCard::from_json(&d).unwrap();
    assert_eq!(restored, card);
    assert!(matches!(
        d.get("patient").unwrap().get("name"),
        Some(JsonValue::Null)
    ));
    assert_eq!(d.get("medications").unwrap().as_array().unwrap().len(), 0);
}

#[test]
fn rule_requires_basis() {
    let mut d = rule_dict();
    d.remove("basis");
    let err = Rule::from_json(&d).unwrap_err();
    assert!(err.message.contains("basis"), "{}", err.message);
}

#[test]
fn rule_rejects_unknown_type_and_severity() {
    let d = with_override(rule_dict(), "type", JsonValue::str("magic_check"));
    let err = Rule::from_json(&d).unwrap_err();
    assert!(err.message.contains("check_type"), "{}", err.message);
    let d = with_override(rule_dict(), "severity", JsonValue::str("超重大风险"));
    let err = Rule::from_json(&d).unwrap_err();
    assert!(err.message.contains("severity"), "{}", err.message);
    let d = with_override(rule_dict(), "channel", JsonValue::str("other"));
    assert!(Rule::from_json(&d).unwrap_err().message.contains("channel"));
}

#[test]
fn rule_ok() {
    let rule = Rule::from_json(&rule_dict()).unwrap();
    assert_eq!(rule.severity, Severity::High);
    assert_eq!(rule.basis.document_no, "国卫医发〔2018〕8号");
    assert_eq!(rule.severity.label(), "较大风险");
    assert_eq!(Severity::NeedConfirm.as_str(), "NEED_CONFIRM");
}

#[test]
fn engine_load_empty_dir() {
    let tmp = std::env::temp_dir().join(format!("mrqc_rules_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let engine = RuleEngine::load_dir(&tmp.to_string_lossy()).unwrap();
    assert!(engine.rules.is_empty());
    std::fs::create_dir_all(tmp.join("rules")).unwrap();
    let engine = RuleEngine::load_dir(&tmp.join("rules").to_string_lossy()).unwrap();
    assert!(engine.rules.is_empty());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn engine_gate_blocks_rule() {
    let engine = RuleEngine::new(vec![Rule::from_json(&rule_dict()).unwrap()]);
    let card = RecordCard::default();
    let mut texts = PartTexts::new();
    texts.set("手术记录", "手术经过顺利".to_string());
    assert!(engine.check(&card, &texts).is_empty());
    let mut texts2 = PartTexts::new();
    texts2.set(
        "出院记录",
        "出院记录：患者于 2026-03-02 治愈出院。".to_string(),
    );
    let findings = engine.check(&card, &texts2);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule_id, "C-DIAG-01");
}

#[test]
fn engine_dispatch_covers_all_check_types() {
    assert_eq!(dispatched_check_types().len(), 7);
    let engine = RuleEngine::builtin().unwrap();
    let types: std::collections::BTreeSet<String> =
        engine.rules.iter().map(|r| r.type_.clone()).collect();
    let expected: std::collections::BTreeSet<String> =
        CHECK_TYPES.iter().map(|s| s.to_string()).collect();
    assert_eq!(types, expected);
}

#[test]
fn engine_no_rules_no_findings() {
    let engine = RuleEngine::new(vec![]);
    assert!(engine
        .check(&RecordCard::default(), &PartTexts::new())
        .is_empty());
}

#[test]
fn engine_builtin_counts() {
    let engine = RuleEngine::builtin().unwrap();
    assert_eq!(engine.rules.len(), 33);
    let ids: std::collections::BTreeSet<&str> =
        engine.rules.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids.len(), 33);
}
