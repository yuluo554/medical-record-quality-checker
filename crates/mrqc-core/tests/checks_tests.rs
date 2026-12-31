//! 七类 check_type 检查函数行为测试（port of tests/test_checks.py）。

use mrqc_core::model::*;
use mrqc_core::parsers::PartTexts;
use mrqc_core::rules::*;
use organ_core::json::JsonValue;

fn engine() -> RuleEngine {
    RuleEngine::builtin().unwrap()
}

fn texts(pairs: &[(&str, &str)]) -> PartTexts {
    let mut pt = PartTexts::new();
    for (k, v) in pairs {
        pt.set(k, v.to_string());
    }
    pt
}

fn run_one(eng: &RuleEngine, rid: &str, card: &RecordCard, t: &[(&str, &str)]) -> Vec<Finding> {
    eng.check(card, &texts(t))
        .into_iter()
        .filter(|f| f.rule_id == rid)
        .collect()
}

fn fve(v: JsonValue, part: &str, quote: &str) -> FieldValue {
    FieldValue::with_evidence(v, part, quote)
}

fn fvs(v: &str, part: &str) -> FieldValue {
    FieldValue::with_evidence(JsonValue::str(v), part, "证据行")
}

fn event(name: &str, time: &str, part: &str, detail: &str) -> TimelineEvent {
    TimelineEvent {
        event: name.to_string(),
        time: Some(fvs(time, part)),
        source_part: part.to_string(),
        detail: detail.to_string(),
    }
}

fn lab(item: &str, critical: bool, value: &str, unit: &str) -> LabResult {
    LabResult {
        item_name: Some(fvs(item, "检验检查报告")),
        value: Some(fvs(value, "检验检查报告")),
        unit: Some(fvs(unit, "检验检查报告")),
        is_critical: Some(FieldValue::with_evidence(
            JsonValue::Bool(critical),
            "检验检查报告",
            &format!("{} {} {} ↓（危急值，参考范围 3.5-5.3）", item, value, unit),
        )),
        ..Default::default()
    }
}

fn card_with_warning(w: &str) -> RecordCard {
    RecordCard {
        parse_warnings: vec![w.to_string()],
        ..Default::default()
    }
}

// ---------------------------------------------------------------- required_field

#[test]
fn required_field_fires_on_parse_warning() {
    let eng = engine();
    let card = card_with_warning("入院记录缺少区块：主诉");
    let f = &run_one(
        &eng,
        "F-REQ-01",
        &card,
        &[("入院记录", "入院记录\n姓名：测试")],
    )[0];
    assert_eq!(f.status, "fail");
    assert_eq!(f.severity, Severity::High);
    assert_eq!(f.evidence[0].part, "入院记录");
    assert!(f.suggestion.contains("主诉"));
}

#[test]
fn required_field_silent_when_part_absent() {
    let eng = engine();
    let card = card_with_warning("入院记录缺少区块：主诉");
    let f = &run_one(&eng, "F-REQ-01", &card, &[])[0];
    assert_eq!(f.status, "pass");
}

#[test]
fn required_field_multi_block_lists_missing() {
    let eng = engine();
    let card = card_with_warning("出院记录缺少区块：出院医嘱");
    let f = &run_one(
        &eng,
        "R-REQ-05",
        &card,
        &[("出院记录", "出院记录\n出院时间：2026-03-01 10:00")],
    )[0];
    assert_eq!(f.status, "fail");
    assert!(f.suggestion.contains("出院医嘱"));
}

// ---------------------------------------------------------------- timeliness

fn timely_card(record_time: &str, admission: &str) -> RecordCard {
    RecordCard {
        patient: PatientInfo {
            admission_date: Some(fvs(admission, "入院记录")),
            ..Default::default()
        },
        timeline: vec![
            event("入院", admission, "入院记录", ""),
            event("入院记录完成", record_time, "入院记录", ""),
        ],
        ..Default::default()
    }
}

#[test]
fn timeliness_pass_within_limit() {
    let eng = engine();
    let f = &run_one(
        &eng,
        "F-TIME-01",
        &timely_card("2026-03-01 09:00", "2026-03-01 08:00"),
        &[],
    )[0];
    assert_eq!(f.status, "pass");
}

#[test]
fn timeliness_fail_beyond_24h() {
    let eng = engine();
    let f = &run_one(
        &eng,
        "F-TIME-01",
        &timely_card("2026-03-02 10:00", "2026-03-01 08:00"),
        &[],
    )[0];
    assert_eq!(f.status, "fail");
    assert!(!f.evidence.is_empty());
    assert!(f.suggestion.contains("26.0"), "{}", f.suggestion);
}

#[test]
fn timeliness_unverified_basis_yields_need_confirm() {
    let eng = engine();
    let card = RecordCard {
        surgeries: vec![Surgery {
            start_time: Some(FieldValue::with_evidence(
                JsonValue::str("2026-03-02 09:00"),
                "手术记录",
                "手术开始时间：2026-03-02 09:00",
            )),
            duration_min: Some(FieldValue::with_evidence(
                JsonValue::Int(60),
                "手术记录",
                "手术结束时间：2026-03-02 10:00",
            )),
            ..Default::default()
        }],
        timeline: vec![
            TimelineEvent {
                time: Some(fve(JsonValue::str("2026-03-02 09:00"), "手术记录", "q")),
                ..event("手术", "2026-03-02 09:00", "手术记录", "")
            },
            TimelineEvent {
                time: Some(fve(JsonValue::str("2026-03-02 20:00"), "病程记录", "q")),
                ..event("术后首次病程", "2026-03-02 20:00", "病程记录", "")
            },
        ],
        ..Default::default()
    };
    let f = &run_one(
        &eng,
        "F-TIME-03",
        &card,
        &[("病程记录", "术后首次病程记录\n2026-03-02 20:00")],
    )[0];
    assert_eq!(f.status, "need_confirm");
    assert_eq!(f.severity, Severity::NeedConfirm);
    assert_eq!(f.basis.as_ref().unwrap().status, "待核对");
}

#[test]
fn timeliness_skips_when_event_missing() {
    let eng = engine();
    let card = RecordCard {
        patient: PatientInfo {
            admission_date: Some(fvs("2026-03-01 08:00", "入院记录")),
            ..Default::default()
        },
        ..Default::default()
    };
    let f = &run_one(&eng, "F-TIME-02", &card, &[])[0];
    assert_eq!(f.status, "pass");
}

// ---------------------------------------------------------------- cross_consistency

#[test]
fn cross_surgery_name_mismatch() {
    let eng = engine();
    let card = RecordCard {
        surgeries: vec![Surgery {
            name: Some(fve(JsonValue::str("腹腔镜胆囊切除术"), "手术记录", "q")),
            ..Default::default()
        }],
        timeline: vec![event(
            "术前讨论",
            "2026-03-01 09:00",
            "病程记录",
            "胆囊切除术",
        )],
        ..Default::default()
    };
    let f = &run_one(
        &eng,
        "C-SURG-01",
        &card,
        &[
            ("病程记录", "术前讨论\n讨论意见：拟施手术：胆囊切除术。"),
            ("手术记录", "手术记录\n手术名称：腹腔镜胆囊切除术"),
        ],
    )[0];
    assert_eq!(f.status, "fail");
    assert!(f.suggestion.contains("腹腔镜胆囊切除术"));
    assert!(f.evidence.iter().any(|e| e.part == "病程记录"));
}

#[test]
fn cross_surgeon_signature_skip_when_signature_missing() {
    let eng = engine();
    let card = RecordCard {
        surgeries: vec![Surgery {
            surgeon: Some(fve(JsonValue::str("张伟"), "手术记录", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "C-SURG-02", &card, &[("手术记录", "手术记录")])[0];
    assert_eq!(f.status, "pass");
}

#[test]
fn cross_surgeon_signature_mismatch() {
    let eng = engine();
    let card = RecordCard {
        surgeries: vec![Surgery {
            surgeon: Some(fve(JsonValue::str("张伟"), "手术记录", "q")),
            ..Default::default()
        }],
        signatures: vec![Signature {
            role: "术者".into(),
            name: Some(fve(JsonValue::str("王芳"), "手术记录", "q")),
            date: None,
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "C-SURG-02", &card, &[("手术记录", "手术记录")])[0];
    assert_eq!(f.status, "fail");
}

#[test]
fn cross_med_stop_after_discharge() {
    let eng = engine();
    let card = RecordCard {
        patient: PatientInfo {
            discharge_date: Some(fve(JsonValue::str("2026-03-05 10:00"), "出院记录", "q")),
            ..Default::default()
        },
        medications: vec![MedicationOrder {
            drug_name: Some(fve(JsonValue::str("注射用头孢呋辛钠"), "医嘱单", "q")),
            stop_time: Some(fve(JsonValue::str("2026-03-06 10:00"), "医嘱单", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "C-ORD-01", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert!(f.suggestion.contains("注射用头孢呋辛钠"));
}

#[test]
fn cross_diagnosis_medication() {
    let eng = engine();
    let dx = Diagnosis {
        type_: "出院".into(),
        name: Some(fve(JsonValue::str("社区获得性肺炎"), "出院记录", "q")),
        icd10: None,
    };
    let no_ab = RecordCard {
        diagnoses: vec![dx.clone()],
        ..Default::default()
    };
    assert_eq!(run_one(&eng, "C-DIAG-01", &no_ab, &[])[0].status, "fail");
    let with_ab = RecordCard {
        diagnoses: vec![dx],
        medications: vec![MedicationOrder {
            drug_name: Some(fve(JsonValue::str("注射用头孢呋辛钠"), "医嘱单", "q")),
            is_antibiotic: Some(fve(JsonValue::Bool(true), "医嘱单", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(run_one(&eng, "C-DIAG-01", &with_ab, &[])[0].status, "pass");
    let other = RecordCard {
        diagnoses: vec![Diagnosis {
            type_: "出院".into(),
            name: Some(fve(JsonValue::str("急性阑尾炎"), "出院记录", "q")),
            icd10: None,
        }],
        ..Default::default()
    };
    assert_eq!(run_one(&eng, "C-DIAG-01", &other, &[])[0].status, "pass");
}

#[test]
fn cross_hospital_days_and_admission_mismatch() {
    let eng = engine();
    let card = RecordCard {
        patient: PatientInfo {
            admission_date: Some(fve(JsonValue::str("2026-03-01 08:00"), "入院记录", "q")),
            discharge_date: Some(fve(JsonValue::str("2026-03-06 10:00"), "出院记录", "q")),
            hospital_days: Some(fve(JsonValue::Int(4), "出院记录", "q")),
            ..Default::default()
        },
        ..Default::default()
    };
    let f = &run_one(&eng, "R-X-06", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert_eq!(
        f.suggestion,
        "住院天数填写 4 天，按出入院日期计算应为 5 天，请核对。"
    );
    let f2 = &run_one(
        &eng,
        "R-X-05",
        &card,
        &[("出院记录", "出院记录\n入院时间：2026-03-01 09:00")],
    )[0];
    assert_eq!(f2.status, "fail");
    assert_eq!(
        f2.suggestion,
        "出院记录入院时间（2026-03-01 09:00）与入院记录（2026-03-01 08:00）不一致，请核对。"
    );
}

#[test]
fn cross_postop_vs_discharge_dx_need_confirm() {
    let eng = engine();
    let card = RecordCard {
        diagnoses: vec![
            Diagnosis {
                type_: "术后".into(),
                name: Some(fve(JsonValue::str("急性化脓性阑尾炎"), "手术记录", "q")),
                icd10: None,
            },
            Diagnosis {
                type_: "出院".into(),
                name: Some(fve(JsonValue::str("急性单纯性阑尾炎"), "出院记录", "q")),
                icd10: None,
            },
        ],
        ..Default::default()
    };
    let f = &run_one(&eng, "R-X-07", &card, &[])[0];
    assert_eq!(f.status, "need_confirm");
    assert_eq!(f.severity, Severity::Medium); // 待人工确认状态不改变规则自身风险级别
}

// ---------------------------------------------------------------- medication_logic

#[test]
fn medication_special_antibiotic_without_approval() {
    let eng = engine();
    let card = RecordCard {
        medications: vec![MedicationOrder {
            drug_name: Some(fve(
                JsonValue::str("注射用亚胺培南西司他丁钠"),
                "医嘱单",
                "q",
            )),
            antibiotic_level: Some(fve(JsonValue::str("特殊使用级"), "医嘱单", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = &run_one(
        &eng,
        "C-ANTI-01",
        &card,
        &[("病程记录", "首次病程记录\n2026-03-01 10:00")],
    )[0];
    assert_eq!(f.status, "fail");
    assert_eq!(f.severity, Severity::Critical);
    let f2 = &run_one(
        &eng,
        "C-ANTI-01",
        &card,
        &[("病程记录", "特殊使用级抗菌药经会诊同意后使用。")],
    )[0];
    assert_eq!(f2.status, "pass");
}

#[test]
fn medication_blood_without_approval_event() {
    let eng = engine();
    let card = RecordCard {
        medications: vec![MedicationOrder {
            drug_name: Some(fve(JsonValue::str("去白细胞悬浮红细胞"), "医嘱单", "q")),
            purpose: Some(fve(JsonValue::str("术中用血"), "医嘱单", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(run_one(&eng, "C-BLOOD-01", &card, &[])[0].status, "fail");
    let with_event = RecordCard {
        medications: card.medications.clone(),
        timeline: vec![event("用血审批", "2026-03-01 12:00", "病程记录", "")],
        ..Default::default()
    };
    assert_eq!(
        run_one(&eng, "C-BLOOD-01", &with_event, &[])[0].status,
        "pass"
    );
}

#[test]
fn medication_order_completeness_and_level() {
    let eng = engine();
    let card = RecordCard {
        medications: vec![MedicationOrder {
            drug_name: Some(fvs("注射用头孢呋辛钠", "医嘱单")),
            stop_time: Some(fvs("2026-03-05 10:00", "医嘱单")),
            is_antibiotic: Some(fvs("true", "医嘱单")),
            ..Default::default()
        }],
        ..Default::default()
    };
    // fix boolean typed field
    let mut card = card;
    card.medications[0].is_antibiotic = Some(FieldValue::of(JsonValue::Bool(true)));
    let f = &run_one(&eng, "R-MED-03", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert!(
        f.suggestion.contains("剂量") || f.suggestion.contains("dose"),
        "{}",
        f.suggestion
    );
    let f4 = &run_one(&eng, "R-MED-04", &card, &[])[0];
    assert_eq!(f4.status, "fail");
    assert!(f4.suggestion.contains("注射用头孢呋辛钠"));
}

// ---------------------------------------------------------------- lab_logic

#[test]
fn lab_critical_without_handling() {
    let eng = engine();
    let card = RecordCard {
        labs: vec![lab("钾", true, "2.5", "mmol/L")],
        ..Default::default()
    };
    let f = &run_one(
        &eng,
        "C-LAB-01",
        &card,
        &[("病程记录", "首次病程记录\n无危急值。")],
    )[0];
    assert_eq!(f.status, "fail");
    assert!(f.suggestion.contains("危急值"));
    let f2 = &run_one(
        &eng,
        "C-LAB-01",
        &card,
        &[("病程记录", "危急值处置记录\n2026-03-01 11:00 复查。")],
    )[0];
    assert_eq!(f2.status, "pass");
}

#[test]
fn lab_critical_hemoglobin_unaddressed() {
    let eng = engine();
    let card = RecordCard {
        labs: vec![lab("血红蛋白", true, "48", "g/L")],
        diagnoses: vec![Diagnosis {
            type_: "出院".into(),
            name: Some(fve(JsonValue::str("社区获得性肺炎"), "出院记录", "q")),
            icd10: None,
        }],
        ..Default::default()
    };
    assert_eq!(
        run_one(&eng, "C-LAB-02", &card, &[("病程记录", "首次病程记录")])[0].status,
        "fail"
    );
    assert_eq!(
        run_one(
            &eng,
            "C-LAB-02",
            &card,
            &[("病程记录", "复查血红蛋白较前上升。")]
        )[0]
        .status,
        "pass"
    );
    let normal = RecordCard {
        labs: vec![lab("血红蛋白", false, "131", "g/L")],
        ..Default::default()
    };
    assert_eq!(
        run_one(&eng, "C-LAB-02", &normal, &[("病程记录", "")])[0].status,
        "pass"
    );
}

#[test]
fn lab_report_time_missing() {
    let eng = engine();
    let card = RecordCard {
        labs: vec![LabResult {
            item_name: Some(fvs("白细胞计数", "检验检查报告")),
            value: Some(fvs("12.3", "检验检查报告")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "R-LAB-03", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert!(f.suggestion.contains("白细胞计数"));
}

// ---------------------------------------------------------------- signature_format

#[test]
fn signature_missing_attending_fails_only_with_discharge_part() {
    let eng = engine();
    let card = RecordCard::default();
    let t = [("出院记录", "出院记录\n出院时间：2026-03-05 10:00")];
    assert_eq!(run_one(&eng, "F-SIGN-01", &card, &t)[0].status, "fail");
    assert_eq!(run_one(&eng, "F-SIGN-01", &card, &[])[0].status, "pass");
}

#[test]
fn signature_missing_operator_when_surgery_present() {
    let eng = engine();
    let card = RecordCard {
        surgeries: vec![Surgery {
            surgeon: Some(fve(JsonValue::str("张伟"), "手术记录", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "F-SIGN-01", &card, &[("出院记录", "出院记录")])[0];
    assert_eq!(f.status, "fail");
    assert!(f.suggestion.contains("术者"));
}

#[test]
fn signature_complete_passes() {
    let eng = engine();
    let mk_sig = |role: &str, name: &str, date: &str| Signature {
        role: role.to_string(),
        name: Some(fvs(name, "x")),
        date: Some(fvs(date, "x")),
    };
    let card = RecordCard {
        surgeries: vec![Surgery {
            surgeon: Some(fve(JsonValue::str("张伟"), "手术记录", "q")),
            ..Default::default()
        }],
        signatures: vec![
            mk_sig("术者", "张伟", "2026-03-01"),
            mk_sig("主治医师", "李四", "2026-03-05"),
            mk_sig("住院医师", "王五", "2026-03-01"),
        ],
        ..Default::default()
    };
    let findings = run_one(
        &eng,
        "F-SIGN-01",
        &card,
        &[("出院记录", "出院记录"), ("入院记录", "入院记录")],
    );
    assert!(findings.iter().all(|f| f.status == "pass"));
    assert_eq!(run_one(&eng, "R-SIGN-02", &card, &[])[0].status, "pass");
    assert_eq!(
        run_one(&eng, "R-SIGN-03", &card, &[("入院记录", "入院记录")])[0].status,
        "pass"
    );
}

#[test]
fn signature_missing_date_and_role() {
    let eng = engine();
    let card = RecordCard {
        patient: PatientInfo {
            name: Some(fvs("张三", "入院记录")),
            ..Default::default()
        },
        signatures: vec![Signature {
            role: "主治医师".into(),
            name: Some(fvs("李四", "出院记录")),
            date: None,
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "R-SIGN-02", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert_eq!(
        f.suggestion,
        "主治医师签名未注明日期，请补签日期（24 小时制）。"
    );
    let f3 = &run_one(&eng, "R-SIGN-03", &card, &[("入院记录", "入院记录")])[0];
    assert_eq!(f3.status, "fail");
}

// ---------------------------------------------------------------- timeline_logic

#[test]
fn timeline_discharge_before_surgery() {
    let eng = engine();
    let card = RecordCard {
        patient: PatientInfo {
            discharge_date: Some(fve(JsonValue::str("2026-03-01 10:00"), "出院记录", "q")),
            ..Default::default()
        },
        surgeries: vec![Surgery {
            start_time: Some(fve(JsonValue::str("2026-03-02 09:00"), "手术记录", "q")),
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = &run_one(&eng, "C-TIME-01", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert_eq!(f.severity, Severity::Critical);
}

#[test]
fn timeline_preop_after_surgery() {
    let eng = engine();
    let card = RecordCard {
        surgeries: vec![Surgery {
            start_time: Some(fve(JsonValue::str("2026-03-02 09:00"), "手术记录", "q")),
            ..Default::default()
        }],
        timeline: vec![event("术前讨论", "2026-03-02 10:00", "病程记录", "")],
        ..Default::default()
    };
    let f = &run_one(&eng, "R-TL-05", &card, &[("手术记录", "手术记录")])[0];
    assert_eq!(f.status, "fail");
}

#[test]
fn timeline_insufficient_data_passes() {
    let eng = engine();
    let t = [("手术记录", "手术记录")];
    for rid in [
        "C-TIME-01",
        "R-TL-04",
        "R-TL-05",
        "R-TL-06",
        "R-TL-07",
        "R-TL-08",
    ] {
        let f = &run_one(&eng, rid, &RecordCard::default(), &t)[0];
        assert_eq!(f.status, "pass", "{}", rid);
    }
}

#[test]
fn timeline_critical_handling_before_report_is_fixed() {
    // Rust fixes the legacy min() empty crash on R-TL-08.
    let eng = engine();
    let card = RecordCard {
        labs: vec![LabResult {
            item_name: Some(fvs("钾", "检验检查报告")),
            report_time: Some(fve(JsonValue::str("2026-02-11 07:15"), "检验检查报告", "q")),
            is_critical: Some(fve(JsonValue::Bool(true), "检验检查报告", "q")),
            ..Default::default()
        }],
        timeline: vec![event("危急值处置", "2026-02-11 07:00", "病程记录", "")],
        ..Default::default()
    };
    let f = &run_one(&eng, "R-TL-08", &card, &[])[0];
    assert_eq!(f.status, "fail");
    assert_eq!(
        f.suggestion,
        "危急值处置时间（2026-02-11 07:00）早于检验报告时间（2026-02-11 07:15），时间轴矛盾，请核对。"
    );
}

// ---------------------------------------------------------------- 门控与分派

#[test]
fn gate_scopes_surgical_rules() {
    let eng = engine();
    let card = RecordCard::default();
    let t = texts(&[("入院记录", "入院记录"), ("出院记录", "出院记录")]);
    let findings = eng.check(&card, &t);
    let fired: Vec<String> = findings
        .iter()
        .filter(|f| {
            ["C-SURG-01", "C-SURG-02", "R-TL-04", "R-TL-05", "F-TIME-03"]
                .contains(&f.rule_id.as_str())
        })
        .map(|f| f.rule_id.clone())
        .collect();
    assert!(fired.is_empty(), "{:?}", fired);
}

#[test]
fn all_seven_types_dispatched() {
    let eng = engine();
    let t = texts(&[("手术记录", "手术记录\n术后首次病程记录")]);
    let findings = eng.check(&RecordCard::default(), &t);
    assert_eq!(findings.len(), eng.rules.len());
    assert!(findings.iter().all(|f| f.status == "pass"));
}
