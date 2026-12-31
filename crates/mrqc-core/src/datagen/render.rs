//! 部件渲染：RecordSpec → 六部件文本 + truth 参数卡（1:1 port of legacy `mrqc.datagen.render`）。

use organ_core::json::JsonValue;

use crate::datagen::spec::{fmt_hm, LabItemSpec, MedSpec, RecordSpec, SurgerySpec};
use crate::model::*;
use crate::util::jstr;

pub const PART_FILENAMES: [(&str, &str); 6] = [
    ("入院记录", "admission.txt"),
    ("病程记录", "course.txt"),
    ("手术记录", "surgery.txt"),
    ("出院记录", "discharge.txt"),
    ("医嘱单", "orders.txt"),
    ("检验检查报告", "labs.txt"),
];

pub fn part_filename(part: &str) -> &'static str {
    PART_FILENAMES
        .iter()
        .find(|(p, _)| *p == part)
        .map(|(_, f)| *f)
        .unwrap_or("unknown.txt")
}

#[derive(Debug, Default)]
pub struct RenderedRecord {
    pub parts: Vec<(String, String)>,
    pub card: RecordCard,
}

fn fv(value: JsonValue, part: &str, quote: &str, unit: &str) -> FieldValue {
    FieldValue {
        value,
        unit: unit.to_string(),
        confidence: 1.0,
        evidence: vec![Evidence::new(part, quote)],
    }
}

fn sget(v: &JsonValue, key: &str) -> String {
    jstr(v.get(key), "")
}

fn join_lines(lines: &[String]) -> String {
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

fn blood_text(surgery: &SurgerySpec) -> String {
    if !surgery.blood_used {
        "未输血".to_string()
    } else {
        format!(
            "术中输注{}{}{}，输血过程顺利",
            surgery.blood_drug, surgery.blood_dose, surgery.blood_dose_unit
        )
    }
}

// ---------------------------------------------------------------- admission

fn render_admission(spec: &RecordSpec, card: &mut RecordCard) -> Vec<String> {
    let p = "入院记录";
    let name_line = format!("姓名：{}    性别：{}", spec.name, spec.gender);
    let mut lines: Vec<String> = vec![
        "入院记录".to_string(),
        name_line,
        format!("年龄：{}岁    科室：{}", spec.age, spec.department),
        format!("床号：{}床    住院号：{}", spec.bed, spec.hospital_no),
        format!("入院时间：{}", fmt_hm(spec.admission.unwrap())),
        format!("记录时间：{}", fmt_hm(spec.record_time.unwrap())),
    ];
    card.patient.name = Some(fv(
        JsonValue::str(spec.name.clone()),
        p,
        &format!("姓名：{}", spec.name),
        "",
    ));
    card.patient.gender = Some(fv(
        JsonValue::str(spec.gender.clone()),
        p,
        &format!("性别：{}", spec.gender),
        "",
    ));
    card.patient.age = Some(fv(
        JsonValue::Int(spec.age),
        p,
        &format!("年龄：{}岁", spec.age),
        "岁",
    ));
    card.patient.department = Some(fv(
        JsonValue::str(spec.department.clone()),
        p,
        &format!("科室：{}", spec.department),
        "",
    ));
    card.patient.bed = Some(fv(
        JsonValue::Int(spec.bed),
        p,
        &format!("床号：{}床", spec.bed),
        "",
    ));
    let adm = fmt_hm(spec.admission.unwrap());
    card.patient.admission_date = Some(fv(
        JsonValue::str(adm.clone()),
        p,
        &format!("入院时间：{}", adm),
        "",
    ));
    card.timeline.push(TimelineEvent {
        event: "入院".to_string(),
        time: Some(fv(
            JsonValue::str(adm.clone()),
            p,
            &format!("入院时间：{}", adm),
            "",
        )),
        source_part: p.to_string(),
        detail: String::new(),
    });
    let rt = fmt_hm(spec.record_time.unwrap());
    card.timeline.push(TimelineEvent {
        event: "入院记录完成".to_string(),
        time: Some(fv(
            JsonValue::str(rt.clone()),
            p,
            &format!("记录时间：{}", rt),
            "",
        )),
        source_part: p.to_string(),
        detail: String::new(),
    });
    if !spec.drop_complaint {
        lines.push(format!("主诉：{}。", spec.complaint));
    }
    lines.extend([
        format!("现病史：{}", spec.hpi),
        format!("既往史：{}", spec.past_history),
        format!("体格检查：{}", spec.pe),
        format!("辅助检查：{}", spec.assist_exam),
        format!("入院诊断：{}", spec.admission_dx),
        format!("诊疗计划：{}", spec.plan_text),
        format!("记录者：{}（住院医师）", spec.resident),
    ]);
    let icd = sget(&spec.template, "icd10");
    let dx_quote = format!("入院诊断：{}", spec.admission_dx);
    card.diagnoses.push(Diagnosis {
        type_: "入院".to_string(),
        name: Some(fv(
            JsonValue::str(spec.admission_dx.clone()),
            p,
            &dx_quote,
            "",
        )),
        icd10: Some(fv(JsonValue::str(icd), p, &dx_quote, "")),
    });
    card.signatures.push(Signature {
        role: "住院医师".to_string(),
        name: Some(fv(
            JsonValue::str(spec.resident.clone()),
            p,
            &format!("记录者：{}（住院医师）", spec.resident),
            "",
        )),
        date: Some(fv(
            JsonValue::str(spec.record_time.unwrap().fmt_date()),
            p,
            &format!("记录时间：{}", fmt_hm(spec.record_time.unwrap())),
            "",
        )),
    });
    lines
}

// ---------------------------------------------------------------- course

fn fill_first_course(spec: &RecordSpec) -> String {
    let tpl = sget(
        spec.template
            .get("first_course")
            .unwrap_or(&JsonValue::Null),
        "features_tpl",
    );
    tpl.replace("{gender}", &spec.gender)
        .replace("{age}", &spec.age.to_string())
        .replace("{complaint}", &spec.complaint)
}

fn fill_postop_course(spec: &RecordSpec) -> String {
    let surg = spec.surgery.as_ref().unwrap();
    let tpl = sget(
        spec.template.get("surgery").unwrap_or(&JsonValue::Null),
        "postop_course_tpl",
    );
    tpl.replace("{anesthesia}", &surg.anesthesia)
        .replace("{op_name}", &surg.performed_name)
        .replace("{blood_ml}", &surg.blood_ml)
        .replace("{blood_text2}", &blood_text(surg))
}

fn render_course(spec: &RecordSpec, card: &mut RecordCard) -> Vec<String> {
    let p = "病程记录";
    let tpl = &spec.template;
    let mut sections: Vec<(crate::util::DateTime, Vec<String>)> = Vec::new();

    let fc = fmt_hm(spec.first_course_time.unwrap());
    let first_lines = vec![
        "首次病程记录".to_string(),
        fc.clone(),
        fill_first_course(spec),
        format!("初步诊断：{}", spec.admission_dx),
        format!("诊断依据：{}", sget(tpl, "diagnosis_basis")),
        format!("鉴别诊断：{}", sget(tpl, "diff_diagnosis")),
        format!("诊疗计划：{}", spec.plan_text),
    ];
    sections.push((spec.first_course_time.unwrap(), first_lines));
    card.timeline.push(TimelineEvent {
        event: "首次病程记录".to_string(),
        time: Some(fv(
            JsonValue::str(fc.clone()),
            p,
            &format!("首次病程记录\n{}", fc),
            "",
        )),
        source_part: p.to_string(),
        detail: String::new(),
    });

    if let Some(surg) = &spec.surgery {
        let dt = fmt_hm(spec.preop_discussion_time.unwrap());
        let disc_lines = vec![
            "术前讨论".to_string(),
            dt.clone(),
            format!(
                "参加人员：{}（主治医师）、{}（住院医师）",
                spec.attending, spec.resident
            ),
            format!(
                "讨论意见：患者{}，术前诊断{}明确，有手术指征，无明确手术禁忌证。拟施手术：{}；拟施术者：{}；拟施麻醉方式：{}。术中术后可能发生的风险已向患者及家属充分交代，签署手术知情同意书。",
                spec.complaint, surg.preop_dx, surg.planned_name, surg.surgeon, surg.anesthesia
            ),
            format!(
                "讨论结论：术前诊断明确，有手术指征，{}行{}。",
                sget(tpl.get("surgery").unwrap_or(&JsonValue::Null), "urgency_word"),
                surg.planned_name
            ),
        ];
        sections.push((spec.preop_discussion_time.unwrap(), disc_lines));
        card.timeline.push(TimelineEvent {
            event: "术前讨论".to_string(),
            time: Some(fv(
                JsonValue::str(dt.clone()),
                p,
                &format!("术前讨论\n{}", dt),
                "",
            )),
            source_part: p.to_string(),
            detail: surg.planned_name.clone(),
        });

        let pc = fmt_hm(spec.postop_course_time.unwrap());
        let post_lines = vec![
            "术后首次病程记录".to_string(),
            pc.clone(),
            fill_postop_course(spec),
        ];
        sections.push((spec.postop_course_time.unwrap(), post_lines));
        card.timeline.push(TimelineEvent {
            event: "术后首次病程".to_string(),
            time: Some(fv(
                JsonValue::str(pc.clone()),
                p,
                &format!("术后首次病程记录\n{}", pc),
                "",
            )),
            source_part: p.to_string(),
            detail: String::new(),
        });
    }

    if let Some(ch) = spec.critical_handling_time {
        if !spec.drop_critical_course {
            let dt = fmt_hm(ch);
            let crit_lines = vec![
                "危急值处置记录".to_string(),
                dt.clone(),
                spec.critical_handling_text.clone(),
            ];
            sections.push((ch, crit_lines));
            card.timeline.push(TimelineEvent {
                event: "危急值处置".to_string(),
                time: Some(fv(
                    JsonValue::str(dt.clone()),
                    p,
                    &format!("危急值处置记录\n{}", dt),
                    "",
                )),
                source_part: p.to_string(),
                detail: String::new(),
            });
        }
    }

    if let Some(ba) = spec.blood_approval_time {
        let dt = fmt_hm(ba);
        let surg = spec.surgery.as_ref().unwrap();
        let blood_lines = vec![
            "输血病程记录".to_string(),
            dt.clone(),
            format!(
                "患者术中出血较多，术中输注{}{}{}，已完善输血前检查、签署输血知情同意书，经{}（主治医师）审核批准，输血过程顺利，无输血不良反应。",
                surg.blood_drug, surg.blood_dose, surg.blood_dose_unit, spec.attending
            ),
        ];
        sections.push((ba, blood_lines));
        card.timeline.push(TimelineEvent {
            event: "用血审批".to_string(),
            time: Some(fv(
                JsonValue::str(dt.clone()),
                p,
                &format!("输血病程记录\n{}", dt),
                "",
            )),
            source_part: p.to_string(),
            detail: String::new(),
        });
    }

    sections.push((
        spec.daily_course_time.unwrap(),
        vec![
            "日常病程记录".to_string(),
            fmt_hm(spec.daily_course_time.unwrap()),
            spec.daily_course_text.clone(),
        ],
    ));

    let mut ordered = sections;
    ordered.sort_by_key(|(t, _)| *t);
    let mut lines: Vec<String> = Vec::new();
    for (_, sec_lines) in ordered {
        lines.extend(sec_lines);
        lines.push(String::new());
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines
}

// ---------------------------------------------------------------- surgery

fn render_surgery(spec: &RecordSpec, card: &mut RecordCard) -> Vec<String> {
    let p = "手术记录";
    let surg = spec.surgery.as_ref().unwrap();
    let start = fmt_hm(surg.start.unwrap());
    let end = fmt_hm(surg.end.unwrap());
    let start_line = format!("手术开始时间：{}", start);
    let end_line = format!("手术结束时间：{}", end);
    let name_line = format!("手术名称：{}", surg.performed_name);
    let surg_tpl = spec.template.get("surgery").unwrap_or(&JsonValue::Null);
    let op_note = sget(surg_tpl, "op_note_tpl")
        .replace("{finding}", &surg.op_finding)
        .replace("{blood_ml}", &surg.blood_ml)
        .replace("{blood_text}", &blood_text(surg));
    let mut lines = vec![
        "手术记录".to_string(),
        format!("术前诊断：{}", surg.preop_dx),
        format!("术后诊断：{}", surg.postop_dx),
        name_line.clone(),
        start_line.clone(),
        end_line.clone(),
        format!("麻醉方式：{}", surg.anesthesia),
        format!("术者：{}", surg.surgeon),
        format!("助手：{}、{}", surg.assistants[0], surg.assistants[1]),
        format!("手术经过：{}", op_note),
        format!("切口愈合等级：{}", surg.incision),
    ];
    let icd = sget(&spec.template, "icd10");
    let pre_quote = format!("术前诊断：{}", surg.preop_dx);
    card.diagnoses.push(Diagnosis {
        type_: "术前".to_string(),
        name: Some(fv(JsonValue::str(surg.preop_dx.clone()), p, &pre_quote, "")),
        icd10: Some(fv(JsonValue::str(icd.clone()), p, &pre_quote, "")),
    });
    let post_quote = format!("术后诊断：{}", surg.postop_dx);
    card.diagnoses.push(Diagnosis {
        type_: "术后".to_string(),
        name: Some(fv(
            JsonValue::str(surg.postop_dx.clone()),
            p,
            &post_quote,
            "",
        )),
        icd10: Some(fv(JsonValue::str(icd), p, &post_quote, "")),
    });
    let assistant_quote = format!("助手：{}、{}", surg.assistants[0], surg.assistants[1]);
    card.surgeries.push(Surgery {
        name: Some(fv(
            JsonValue::str(surg.performed_name.clone()),
            p,
            &name_line,
            "",
        )),
        start_time: Some(fv(JsonValue::str(start.clone()), p, &start_line, "")),
        duration_min: Some(fv(JsonValue::Int(surg.duration_min), p, &end_line, "分钟")),
        surgeon: Some(fv(
            JsonValue::str(surg.surgeon.clone()),
            p,
            &format!("术者：{}", surg.surgeon),
            "",
        )),
        assistants: vec![
            fv(
                JsonValue::str(surg.assistants[0].clone()),
                p,
                &assistant_quote,
                "",
            ),
            fv(
                JsonValue::str(surg.assistants[1].clone()),
                p,
                &assistant_quote,
                "",
            ),
        ],
        anesthesia: Some(fv(
            JsonValue::str(surg.anesthesia.clone()),
            p,
            &format!("麻醉方式：{}", surg.anesthesia),
            "",
        )),
        incision_healing: Some(fv(
            JsonValue::str(surg.incision.clone()),
            p,
            &format!("切口愈合等级：{}", surg.incision),
            "",
        )),
    });
    card.timeline.push(TimelineEvent {
        event: "手术".to_string(),
        time: Some(fv(JsonValue::str(start.clone()), p, &start_line, "")),
        source_part: p.to_string(),
        detail: String::new(),
    });
    if spec.drop_signature != "operator" {
        let sig_line = format!("术者签名：{}（术者）", surg.operator_signed_name);
        lines.push(sig_line.clone());
        card.signatures.push(Signature {
            role: "术者".to_string(),
            name: Some(fv(
                JsonValue::str(surg.operator_signed_name.clone()),
                p,
                &sig_line,
                "",
            )),
            date: Some(fv(
                JsonValue::str(surg.start.unwrap().fmt_date()),
                p,
                &start_line,
                "",
            )),
        });
    }
    lines
}

// ---------------------------------------------------------------- discharge

fn build_course_through(spec: &RecordSpec) -> String {
    let tpl = &spec.template;
    let base = sget(tpl, "course_through_tpl").replace("{complaint}", &spec.complaint);
    if let Some(surg) = &spec.surgery {
        base.replace("{op_dt}", &fmt_hm(surg.start.unwrap()))
            .replace("{anesthesia}", &surg.anesthesia)
            .replace("{op_name}", &surg.performed_name)
    } else {
        base.replace("{ab}", &sget(tpl, "ab_display"))
            .replace("{days}", &spec.hospital_days.to_string())
    }
}

fn render_discharge(spec: &RecordSpec, card: &mut RecordCard) -> Vec<String> {
    let p = "出院记录";
    let tpl = &spec.template;
    let course_through = build_course_through(spec);
    let adm_line = format!("入院时间：{}", fmt_hm(spec.admission.unwrap()));
    let dis_line = format!("出院时间：{}", fmt_hm(spec.discharge.unwrap()));
    let days_line = format!("住院天数：{}天", spec.hospital_days);
    let dx_line = format!("出院诊断：{}", spec.discharge_dx);
    let mut lines = vec![
        "出院记录".to_string(),
        format!(
            "姓名：{}  性别：{}  年龄：{}岁  科室：{}  床号：{}床",
            spec.name, spec.gender, spec.age, spec.department, spec.bed
        ),
        format!("住院号：{}", spec.hospital_no),
        adm_line,
        dis_line.clone(),
        days_line.clone(),
        format!("入院诊断：{}", spec.admission_dx),
        dx_line.clone(),
        format!("诊疗经过：{}", course_through),
        "出院情况：患者一般情况可，生命体征平稳，无特殊不适。".to_string(),
        format!("出院医嘱：{}", spec.discharge_orders),
        format!("记录者：{}（住院医师）", spec.resident),
    ];
    card.patient.discharge_date = Some(fv(
        JsonValue::str(fmt_hm(spec.discharge.unwrap())),
        p,
        &dis_line,
        "",
    ));
    card.patient.hospital_days = Some(fv(JsonValue::Int(spec.hospital_days), p, &days_line, "天"));
    card.timeline.push(TimelineEvent {
        event: "出院".to_string(),
        time: Some(fv(
            JsonValue::str(fmt_hm(spec.discharge.unwrap())),
            p,
            &dis_line,
            "",
        )),
        source_part: p.to_string(),
        detail: String::new(),
    });
    card.diagnoses.push(Diagnosis {
        type_: "出院".to_string(),
        name: Some(fv(
            JsonValue::str(spec.discharge_dx.clone()),
            p,
            &dx_line,
            "",
        )),
        icd10: Some(fv(JsonValue::str(sget(tpl, "icd10")), p, &dx_line, "")),
    });
    if spec.drop_signature != "attending" {
        let sig_line = format!("上级审签：{}（主治医师）", spec.attending);
        lines.push(sig_line.clone());
        card.signatures.push(Signature {
            role: "主治医师".to_string(),
            name: Some(fv(JsonValue::str(spec.attending.clone()), p, &sig_line, "")),
            date: Some(fv(
                JsonValue::str(spec.discharge.unwrap().fmt_date()),
                p,
                &dis_line,
                "",
            )),
        });
    }
    lines
}

// ---------------------------------------------------------------- orders

fn card_med(card: &mut RecordCard, m: &MedSpec, part: &str, line: &str) {
    card.medications.push(MedicationOrder {
        drug_name: Some(fv(JsonValue::str(m.drug.clone()), part, line, "")),
        dose: Some(fv(JsonValue::str(m.dose.clone()), part, line, &m.dose_unit)),
        dose_unit: Some(fv(JsonValue::str(m.dose_unit.clone()), part, line, "")),
        route: Some(fv(JsonValue::str(m.route.clone()), part, line, "")),
        frequency: if !m.frequency.is_empty() {
            Some(fv(JsonValue::str(m.frequency.clone()), part, line, ""))
        } else {
            None
        },
        start_time: Some(fv(JsonValue::str(fmt_hm(m.start)), part, line, "")),
        stop_time: m
            .stop
            .map(|s| fv(JsonValue::str(fmt_hm(s)), part, line, "")),
        is_antibiotic: Some(fv(JsonValue::Bool(m.is_antibiotic), part, line, "")),
        antibiotic_level: if !m.antibiotic_level.is_empty() {
            Some(fv(
                JsonValue::str(m.antibiotic_level.clone()),
                part,
                line,
                "",
            ))
        } else {
            None
        },
        purpose: if m.is_blood {
            Some(fv(JsonValue::str("术中用血"), part, line, ""))
        } else {
            None
        },
    });
}

fn render_orders(spec: &RecordSpec, card: &mut RecordCard) -> Vec<String> {
    let p = "医嘱单";
    let mut lines = vec![
        "长期医嘱单".to_string(),
        "开始日期时间        医嘱内容                                        医师签名    停止日期时间        医师签名".to_string(),
    ];
    let admit_start = fmt_hm(spec.admission.unwrap().with_minute(0));
    lines.push(format!(
        "{}  {}护理常规  {}",
        admit_start, spec.department, spec.resident
    ));
    lines.push(format!("{}  二级护理  {}", admit_start, spec.resident));
    if let Some(surg) = &spec.surgery {
        lines.push(format!(
            "{}  禁食水  {}  {}  {}",
            admit_start,
            spec.resident,
            fmt_hm(surg.start.unwrap()),
            spec.resident
        ));
        lines.push(format!(
            "{}  流质饮食  {}",
            fmt_hm(spec.postop_course_time.unwrap()),
            spec.resident
        ));
    }
    let longterm: Vec<&MedSpec> = spec.meds.iter().filter(|m| m.longterm).collect();
    let temp: Vec<&MedSpec> = spec.meds.iter().filter(|m| !m.longterm).collect();
    for m in &longterm {
        let line = format!(
            "{}  {} {}{} {} {}  {}  {}  {}",
            fmt_hm(m.start),
            m.drug,
            m.dose,
            m.dose_unit,
            m.route,
            m.frequency,
            spec.resident,
            fmt_hm(m.stop.unwrap()),
            spec.resident
        );
        lines.push(line.clone());
        card_med(card, m, p, &line);
    }
    lines.push(String::new());
    lines.push("临时医嘱单".to_string());
    lines.push(
        "开始日期时间        医嘱内容                                        医师签名".to_string(),
    );
    for m in &temp {
        let line = format!(
            "{}  {} {}{} {} {}  {}",
            fmt_hm(m.start),
            m.drug,
            m.dose,
            m.dose_unit,
            m.route,
            m.frequency,
            spec.resident
        );
        lines.push(line.clone());
        card_med(card, m, p, &line);
    }
    lines
}

// ---------------------------------------------------------------- labs

fn render_labs(spec: &RecordSpec, card: &mut RecordCard) -> Vec<String> {
    let p = "检验检查报告";
    let mut lines = vec!["检验检查报告".to_string()];
    for report in &spec.lab_reports {
        lines.push(format!("【{}】", report.category));
        let rt = fmt_hm(report.report_time.unwrap());
        let rt_line = format!("报告时间：{}", rt);
        lines.push(rt_line.clone());
        for item in &report.items {
            if let Some(vt) = &item.value_text {
                let item_line = format!("检查所见：{}", vt);
                lines.push(item_line.clone());
                card.labs.push(LabResult {
                    item_name: Some(fv(JsonValue::str(item.item.clone()), p, &item_line, "")),
                    value: None,
                    value_text: Some(fv(JsonValue::str(vt.clone()), p, &item_line, "")),
                    unit: None,
                    abnormal_flag: None,
                    is_critical: None,
                    report_time: Some(fv(JsonValue::str(rt.clone()), p, &rt_line, "")),
                });
            } else {
                let crit_txt = if item.critical { "危急值，" } else { "" };
                let item_line = format!(
                    "{} {} {} {}（{}参考范围 {}）",
                    item.item,
                    item.value.clone().unwrap_or_default(),
                    item.unit,
                    item.flag,
                    crit_txt,
                    item.ref_
                );
                lines.push(item_line.clone());
                card.labs
                    .push(lab_numeric(item, p, &item_line, &rt, &rt_line));
            }
        }
    }
    lines
}

fn lab_numeric(item: &LabItemSpec, p: &str, line: &str, rt: &str, rt_line: &str) -> LabResult {
    LabResult {
        item_name: Some(fv(JsonValue::str(item.item.clone()), p, line, "")),
        value: Some(fv(
            JsonValue::str(item.value.clone().unwrap_or_default()),
            p,
            line,
            "",
        )),
        value_text: None,
        unit: Some(fv(JsonValue::str(item.unit.clone()), p, line, "")),
        abnormal_flag: Some(fv(JsonValue::str(item.flag.clone()), p, line, "")),
        is_critical: Some(fv(JsonValue::Bool(item.critical), p, line, "")),
        report_time: Some(fv(JsonValue::str(rt.to_string()), p, rt_line, "")),
    }
}

// ---------------------------------------------------------------- assemble

pub fn render_record(spec: &RecordSpec) -> RenderedRecord {
    let mut out = RenderedRecord::default();
    let mut card = RecordCard::default();
    out.parts.push((
        "入院记录".to_string(),
        join_lines(&render_admission(spec, &mut card)),
    ));
    out.parts.push((
        "病程记录".to_string(),
        join_lines(&render_course(spec, &mut card)),
    ));
    if spec.surgery.is_some() {
        out.parts.push((
            "手术记录".to_string(),
            join_lines(&render_surgery(spec, &mut card)),
        ));
    }
    out.parts.push((
        "出院记录".to_string(),
        join_lines(&render_discharge(spec, &mut card)),
    ));
    out.parts.push((
        "医嘱单".to_string(),
        join_lines(&render_orders(spec, &mut card)),
    ));
    out.parts.push((
        "检验检查报告".to_string(),
        join_lines(&render_labs(spec, &mut card)),
    ));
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
    out.card = card;
    out
}
