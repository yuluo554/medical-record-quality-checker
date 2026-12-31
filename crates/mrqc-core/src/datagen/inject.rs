//! 缺陷注入器：对干净 RecordSpec 做确定性变异（1:1 port of legacy `mrqc.datagen.inject`）。

use organ_core::exit::OrganError;
use organ_core::json::JsonValue;

use crate::datagen::rng::DetRng;
use crate::datagen::spec::{fmt_hm, snap, MedSpec, RecordSpec};
use crate::util::{jstr, py_splitlines};

pub struct InjectionMeta {
    pub defect_id: &'static str,
    pub channel: &'static str,
    pub check_type: &'static str,
    pub description: &'static str,
    pub diseases: &'static [&'static str],
    pub also_expect: &'static [&'static str],
    pub apply: fn(&mut RecordSpec, &JsonValue, &mut DetRng, i64) -> Result<JsonValue, OrganError>,
}

pub const INJECTION_ORDER: [&str; 14] = [
    "F-REQ-01",
    "F-SIGN-01",
    "F-TIME-01",
    "F-TIME-02",
    "F-TIME-03",
    "C-DIAG-01",
    "C-SURG-01",
    "C-SURG-02",
    "C-LAB-01",
    "C-LAB-02",
    "C-ORD-01",
    "C-ANTI-01",
    "C-BLOOD-01",
    "C-TIME-01",
];

pub const INJECTIONS: [InjectionMeta; 14] = [
    InjectionMeta {
        defect_id: "F-REQ-01",
        channel: "formal",
        check_type: "required_field",
        description: "缺主诉必填段（删除主诉行）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &[],
        apply: inj_f_req_01,
    },
    InjectionMeta {
        defect_id: "F-SIGN-01",
        channel: "formal",
        check_type: "signature_format",
        description: "缺术者/上级签名（删除签名行）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &[],
        apply: inj_f_sign_01,
    },
    InjectionMeta {
        defect_id: "F-TIME-01",
        channel: "formal",
        check_type: "timeliness",
        description: "入院记录完成超24小时（改记录时间）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &[],
        apply: inj_f_time_01,
    },
    InjectionMeta {
        defect_id: "F-TIME-02",
        channel: "formal",
        check_type: "timeliness",
        description: "首次病程记录超8小时（改完成时间）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &[],
        apply: inj_f_time_02,
    },
    InjectionMeta {
        defect_id: "F-TIME-03",
        channel: "formal",
        check_type: "timeliness",
        description: "术后首次病程记录超时限（改完成时间）",
        diseases: &["appendicitis", "gallstone", "appendicitis"],
        also_expect: &[],
        apply: inj_f_time_03,
    },
    InjectionMeta {
        defect_id: "C-DIAG-01",
        channel: "integrity",
        check_type: "cross_consistency",
        description: "出院诊断与用药不匹配（删除全部抗菌药医嘱）",
        diseases: &["cap", "cap", "cap"],
        also_expect: &[],
        apply: inj_c_diag_01,
    },
    InjectionMeta {
        defect_id: "C-SURG-01",
        channel: "integrity",
        check_type: "cross_consistency",
        description: "手术记录与术前讨论术式不一致（改手术名称）",
        diseases: &["appendicitis", "gallstone", "appendicitis"],
        also_expect: &[],
        apply: inj_c_surg_01,
    },
    InjectionMeta {
        defect_id: "C-SURG-02",
        channel: "integrity",
        check_type: "cross_consistency",
        description: "手术记录术者与签名不一致（改术者签名姓名）",
        diseases: &["appendicitis", "gallstone", "appendicitis"],
        also_expect: &[],
        apply: inj_c_surg_02,
    },
    InjectionMeta {
        defect_id: "C-LAB-01",
        channel: "integrity",
        check_type: "lab_logic",
        description: "危急值无病程处置记录（删危急值处置段）",
        diseases: &["cap", "cap", "cap"],
        also_expect: &[],
        apply: inj_c_lab_01,
    },
    InjectionMeta {
        defect_id: "C-LAB-02",
        channel: "integrity",
        check_type: "lab_logic",
        description: "重度贫血值无处置与诊断（改血红蛋白值）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &["C-LAB-01"],
        apply: inj_c_lab_02,
    },
    InjectionMeta {
        defect_id: "C-ORD-01",
        channel: "integrity",
        check_type: "cross_consistency",
        description: "医嘱停止时间晚于出院时间（改停止时间）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &[],
        apply: inj_c_ord_01,
    },
    InjectionMeta {
        defect_id: "C-ANTI-01",
        channel: "integrity",
        check_type: "medication_logic",
        description: "特殊使用级抗菌药无审批记录（加特殊级抗菌药医嘱）",
        diseases: &["cap", "appendicitis", "gallstone"],
        also_expect: &[],
        apply: inj_c_anti_01,
    },
    InjectionMeta {
        defect_id: "C-BLOOD-01",
        channel: "integrity",
        check_type: "medication_logic",
        description: "术中用血无审核审批记录（加输血医嘱且无审批病程）",
        diseases: &["gallstone", "gallstone", "gallstone"],
        also_expect: &[],
        apply: inj_c_blood_01,
    },
    InjectionMeta {
        defect_id: "C-TIME-01",
        channel: "integrity",
        check_type: "timeline_logic",
        description: "出院时间早于手术时间（改出院时间）",
        diseases: &["appendicitis", "gallstone", "appendicitis"],
        also_expect: &[],
        apply: inj_c_time_01,
    },
];

pub fn injection_meta(defect_id: &str) -> Option<&'static InjectionMeta> {
    INJECTIONS.iter().find(|m| m.defect_id == defect_id)
}

/// 执行注入，返回 defects.json 的 params；未注册 ID 返回 None。
pub fn apply_injection(
    defect_id: &str,
    spec: &mut RecordSpec,
    template: &JsonValue,
    rng: &mut DetRng,
    k: i64,
) -> Option<Result<JsonValue, OrganError>> {
    let meta = injection_meta(defect_id)?;
    Some((meta.apply)(spec, template, rng, k))
}

fn sget(v: &JsonValue, key: &str) -> String {
    jstr(v.get(key), "")
}

fn arr<'a>(v: &'a JsonValue, key: &str) -> &'a [JsonValue] {
    v.get(key).and_then(|x| x.as_array()).unwrap_or(&[])
}

fn obj<'a>(v: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    v.get(key).filter(|x| x.as_object().is_some())
}

fn value_error(msg: &str) -> OrganError {
    OrganError::value_error(msg)
}

fn inj_f_req_01(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    _rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    spec.drop_complaint = true;
    Ok(JsonValue::obj(vec![(
        "removed_section",
        JsonValue::str("主诉"),
    )]))
}

fn inj_f_sign_01(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    _rng: &mut DetRng,
    k: i64,
) -> Result<JsonValue, OrganError> {
    if spec.surgery.is_some() && k % 2 == 1 {
        spec.drop_signature = "operator".to_string();
        return Ok(JsonValue::obj(vec![(
            "removed_line",
            JsonValue::str("手术记录-术者签名"),
        )]));
    }
    spec.drop_signature = "attending".to_string();
    Ok(JsonValue::obj(vec![(
        "removed_line",
        JsonValue::str("出院记录-上级审签"),
    )]))
}

fn inj_f_time_01(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let m = rng.randint(26 * 60, 32 * 60);
    let rt = snap(spec.admission.unwrap(), m, rng);
    spec.record_time = Some(rt);
    Ok(JsonValue::obj(vec![
        ("field", JsonValue::str("入院记录-记录时间")),
        ("value", JsonValue::str(fmt_hm(rt))),
        ("limit_hours", JsonValue::Int(24)),
    ]))
}

fn inj_f_time_02(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let m = rng.randint(9 * 60, 14 * 60);
    let ft = snap(spec.admission.unwrap(), m, rng);
    spec.first_course_time = Some(ft);
    Ok(JsonValue::obj(vec![
        ("field", JsonValue::str("首次病程记录-完成时间")),
        ("value", JsonValue::str(fmt_hm(ft))),
        ("limit_hours", JsonValue::Int(8)),
    ]))
}

fn inj_f_time_03(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let end = match &spec.surgery {
        None => return Err(value_error("F-TIME-03 只适用于手术病种")),
        Some(s) => s.end.unwrap(),
    };
    let m = rng.randint(9 * 60, 13 * 60);
    let pt = snap(end, m, rng);
    spec.postop_course_time = Some(pt);
    Ok(JsonValue::obj(vec![
        ("field", JsonValue::str("术后首次病程记录-完成时间")),
        ("value", JsonValue::str(fmt_hm(pt))),
        ("limit_hours", JsonValue::str("即时（待核对）")),
    ]))
}

fn inj_c_diag_01(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    _rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let before = spec.meds.len();
    let removed: Vec<JsonValue> = spec
        .meds
        .iter()
        .filter(|m| m.is_antibiotic)
        .map(|m| JsonValue::str(m.drug.clone()))
        .collect();
    spec.meds.retain(|m| !m.is_antibiotic);
    let after = spec.meds.len();
    Ok(JsonValue::obj(vec![
        ("removed_antibiotics", JsonValue::Array(removed)),
        ("meds_before", JsonValue::Int(before as i64)),
        ("meds_after", JsonValue::Int(after as i64)),
    ]))
}

fn inj_c_surg_01(
    spec: &mut RecordSpec,
    tpl: &JsonValue,
    _rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    if spec.surgery.is_none() {
        return Err(value_error("C-SURG-01 只适用于手术病种"));
    }
    let alt = obj(tpl, "surgery")
        .map(|s| sget(s, "alt_name"))
        .unwrap_or_default();
    let planned = spec.surgery.as_ref().unwrap().planned_name.clone();
    spec.surgery.as_mut().unwrap().performed_name = alt.clone();
    Ok(JsonValue::obj(vec![
        ("surgery_name_in_record", JsonValue::str(alt)),
        ("planned_name_in_discussion", JsonValue::str(planned)),
    ]))
}

fn inj_c_surg_02(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let surgeon = match &spec.surgery {
        None => return Err(value_error("C-SURG-02 只适用于手术病种")),
        Some(s) => s.surgeon.clone(),
    };
    let candidates = ["王芳", "刘洋", "陈静", "杨帆", "赵磊", "周敏"];
    let pool: Vec<&str> = candidates
        .iter()
        .copied()
        .filter(|d| *d != surgeon)
        .collect();
    let signed = rng.choice(&pool).to_string();
    spec.surgery.as_mut().unwrap().operator_signed_name = signed.clone();
    Ok(JsonValue::obj(vec![
        ("surgeon_in_body", JsonValue::str(surgeon)),
        ("surgeon_in_signature", JsonValue::str(signed)),
    ]))
}

fn inj_c_lab_01(
    spec: &mut RecordSpec,
    tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let crit_category = sget(tpl, "critical_category");
    let crit_item = sget(tpl, "critical_item");
    if spec.critical_value.is_empty() {
        for entry in arr(tpl, "labs") {
            if sget(entry, "category") == crit_category {
                for item in arr(entry, "items") {
                    if sget(item, "item") == crit_item && !arr(item, "critical_pool").is_empty() {
                        let pool: Vec<String> = arr(item, "critical_pool")
                            .iter()
                            .map(|x| jstr(Some(x), ""))
                            .collect();
                        let cv = rng.choice(&pool);
                        spec.critical_value = cv.clone();
                        let m = rng.randint(20 * 60, 32 * 60);
                        let crit_time = snap(spec.admission.unwrap(), m, rng);
                        for report in spec.lab_reports.iter_mut() {
                            if report.category == crit_category {
                                report.report_time = Some(crit_time);
                                for li in report.items.iter_mut() {
                                    if li.item == crit_item {
                                        li.value = Some(cv.clone());
                                        li.flag = "↓".to_string();
                                        li.critical = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let m2 = rng.randint(20 * 60, 32 * 60);
        spec.critical_handling_time = Some(snap(spec.admission.unwrap(), m2 + 30, rng));
        let cv = spec.critical_value.clone();
        spec.critical_handling_text = sget(tpl, "critical_handling_tpl").replace("{v}", &cv);
    }
    spec.drop_critical_course = true;
    Ok(JsonValue::obj(vec![
        ("lab_item", JsonValue::str(crit_item)),
        (
            "critical_value",
            JsonValue::str(spec.critical_value.clone()),
        ),
        ("removed_section", JsonValue::str("危急值处置记录")),
    ]))
}

fn inj_c_lab_02(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    _rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    for report in spec.lab_reports.iter_mut() {
        let category = report.category.clone();
        for item in report.items.iter_mut() {
            if item.item == "血红蛋白" {
                item.value = Some("48".to_string());
                item.flag = "↓".to_string();
                item.critical = true;
                return Ok(JsonValue::obj(vec![
                    ("lab_item", JsonValue::str("血红蛋白")),
                    ("value", JsonValue::str("48")),
                    ("report_category", JsonValue::str(category)),
                ]));
            }
        }
    }
    Err(value_error("模板缺少血红蛋白检验项"))
}

fn inj_c_ord_01(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let discharge = spec.discharge.unwrap();
    for m in spec.meds.iter_mut() {
        if m.longterm && m.is_antibiotic && m.stop.is_some() {
            let off = rng.randint(24 * 60, 26 * 60);
            let stop = snap(discharge, off, rng);
            m.stop = Some(stop);
            let drug = m.drug.clone();
            return Ok(JsonValue::obj(vec![
                ("drug", JsonValue::str(drug)),
                ("stop_time", JsonValue::str(fmt_hm(stop))),
                ("discharge_time", JsonValue::str(fmt_hm(discharge))),
            ]));
        }
    }
    Err(value_error("记录中没有可注入的长期抗菌药医嘱"))
}

fn inj_c_anti_01(
    spec: &mut RecordSpec,
    tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let special = obj(tpl, "meds")
        .and_then(|m| obj(m, "special_antibiotic"))
        .cloned()
        .unwrap_or(JsonValue::Null);
    let start = snap(spec.admission.unwrap(), 24 * 60, rng);
    let stop = snap(spec.discharge.unwrap(), -120, rng);
    spec.meds.push(MedSpec {
        drug: sget(&special, "drug"),
        dose: sget(&special, "dose"),
        dose_unit: sget(&special, "dose_unit"),
        route: sget(&special, "route"),
        frequency: sget(&special, "frequency"),
        longterm: true,
        is_antibiotic: true,
        antibiotic_level: sget(&special, "level"),
        is_blood: false,
        start,
        stop: Some(stop),
    });
    Ok(JsonValue::obj(vec![
        ("drug", JsonValue::str(sget(&special, "drug"))),
        ("antibiotic_level", JsonValue::str(sget(&special, "level"))),
        ("approval_record", JsonValue::str("无")),
    ]))
}

fn inj_c_blood_01(
    spec: &mut RecordSpec,
    tpl: &JsonValue,
    _rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    if spec.surgery.is_none() {
        return Err(value_error("C-BLOOD-01 只适用于用血变体病种"));
    }
    let blood = obj(tpl, "blood_product")
        .cloned()
        .unwrap_or(JsonValue::Null);
    let drug = sget(&blood, "drug");
    let dose = sget(&blood, "dose");
    let dose_unit = sget(&blood, "dose_unit");
    {
        let surg = spec.surgery.as_mut().unwrap();
        surg.blood_used = true;
        surg.blood_approved = false;
        surg.blood_drug = drug.clone();
        surg.blood_dose = dose.clone();
        surg.blood_dose_unit = dose_unit.clone();
    }
    spec.blood_approval_time = None;
    if !spec.meds.iter().any(|m| m.is_blood) {
        let start = spec.surgery.as_ref().unwrap().start.unwrap();
        spec.meds.push(MedSpec {
            drug,
            dose: dose.clone(),
            dose_unit: dose_unit.clone(),
            route: sget(&blood, "route"),
            frequency: sget(&blood, "frequency"),
            longterm: false,
            is_antibiotic: false,
            antibiotic_level: String::new(),
            is_blood: true,
            start,
            stop: None,
        });
    }
    Ok(JsonValue::obj(vec![
        ("drug", JsonValue::str(sget(&blood, "drug"))),
        ("dose", JsonValue::str(format!("{}{}", dose, dose_unit))),
        ("approval_record", JsonValue::str("无")),
    ]))
}

fn inj_c_time_01(
    spec: &mut RecordSpec,
    _tpl: &JsonValue,
    rng: &mut DetRng,
    _k: i64,
) -> Result<JsonValue, OrganError> {
    let start = match &spec.surgery {
        None => return Err(value_error("C-TIME-01 只适用于手术病种")),
        Some(s) => s.start.unwrap(),
    };
    let discharge = snap(start, -23 * 60, rng);
    spec.discharge = Some(discharge);
    spec.hospital_days = discharge.date_days() - spec.admission.unwrap().date_days();
    for m in spec.meds.iter_mut() {
        if m.longterm && m.stop.is_some() {
            let stop = snap(discharge, -120, rng);
            m.stop = Some(stop);
        }
    }
    Ok(JsonValue::obj(vec![
        ("discharge_time", JsonValue::str(fmt_hm(discharge))),
        ("surgery_time", JsonValue::str(fmt_hm(start))),
    ]))
}

#[allow(dead_code)]
fn _unused(s: &str) -> usize {
    py_splitlines(s).len()
}
