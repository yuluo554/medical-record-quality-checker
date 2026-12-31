//! 合成病历规格：一次住院的全部槽位值（模板池 + 确定性 RNG → RecordSpec）。
//! 1:1 port of legacy `mrqc.datagen.spec` (including RNG consumption order).

use organ_core::json::JsonValue;

use crate::datagen::rng::DetRng;
use crate::util::{jbool, ji64, jstr, py_strip, DateTime};

pub const TEMPLATE_FILES: [(&str, &str); 3] = [
    (
        "appendicitis",
        include_str!("../../../../data/templates/appendicitis.json"),
    ),
    ("cap", include_str!("../../../../data/templates/cap.json")),
    (
        "gallstone",
        include_str!("../../../../data/templates/gallstone.json"),
    ),
];

pub const TEMPLATE_ORDER: [&str; 3] = ["cap", "appendicitis", "gallstone"];

pub const PATIENT_NAMES: [&str; 30] = [
    "陈国强",
    "林淑芬",
    "王建国",
    "赵秀英",
    "李卫东",
    "周丽华",
    "吴志强",
    "郑爱珍",
    "孙永刚",
    "马春兰",
    "朱建军",
    "胡桂芳",
    "郭海涛",
    "何雪梅",
    "黄文斌",
    "罗春燕",
    "梁国庆",
    "宋雅琴",
    "唐立新",
    "许凤英",
    "韩德福",
    "冯秀兰",
    "曹振宇",
    "彭玉华",
    "程晓东",
    "董玉梅",
    "袁明辉",
    "蒋丽萍",
    "杜长江",
    "贺明兰",
];

pub const DOCTOR_NAMES: [&str; 12] = [
    "张伟",
    "王芳",
    "李建国",
    "刘洋",
    "陈静",
    "杨帆",
    "赵磊",
    "周敏",
    "吴刚",
    "郑华",
    "孙明",
    "徐丽",
];

/// data/templates/*.json keyed by template_id (sorted filename order).
pub fn load_templates() -> Vec<(String, JsonValue)> {
    let mut out: Vec<(String, JsonValue)> = Vec::new();
    for (_, text) in TEMPLATE_FILES {
        let tpl = organ_core::json::parse(text).expect("embedded template JSON must parse");
        let id = jstr(tpl.get("template_id"), "");
        out.push((id, tpl));
    }
    out
}

#[derive(Clone, Debug)]
pub struct MedSpec {
    pub drug: String,
    pub dose: String,
    pub dose_unit: String,
    pub route: String,
    pub frequency: String,
    pub start: DateTime,
    pub stop: Option<DateTime>,
    pub longterm: bool,
    pub is_antibiotic: bool,
    pub antibiotic_level: String,
    pub is_blood: bool,
}

#[derive(Clone, Debug)]
pub struct LabItemSpec {
    pub item: String,
    pub value: Option<String>,
    pub value_text: Option<String>,
    pub unit: String,
    pub flag: String,
    pub critical: bool,
    pub ref_: String,
}

#[derive(Clone, Debug)]
pub struct LabReportSpec {
    pub category: String,
    pub report_time: Option<DateTime>,
    pub items: Vec<LabItemSpec>,
}

#[derive(Clone, Debug, Default)]
pub struct SurgerySpec {
    pub performed_name: String,
    pub planned_name: String,
    pub preop_dx: String,
    pub postop_dx: String,
    pub start: Option<DateTime>,
    pub end: Option<DateTime>,
    pub duration_min: i64,
    pub surgeon: String,
    pub operator_signed_name: String,
    pub assistants: Vec<String>,
    pub anesthesia: String,
    pub incision: String,
    pub op_finding: String,
    pub blood_ml: String,
    pub blood_used: bool,
    pub blood_approved: bool,
    pub blood_drug: String,
    pub blood_dose: String,
    pub blood_dose_unit: String,
}

#[derive(Clone, Debug)]
pub struct RecordSpec {
    pub record_id: String,
    pub template_id: String,
    pub template: JsonValue,
    pub hospital_no: String,
    pub name: String,
    pub gender: String,
    pub age: i64,
    pub department: String,
    pub bed: i64,
    pub admission: Option<DateTime>,
    pub discharge: Option<DateTime>,
    pub hospital_days: i64,
    pub record_time: Option<DateTime>,
    pub first_course_time: Option<DateTime>,
    pub complaint: String,
    pub hpi: String,
    pub past_history: String,
    pub pe: String,
    pub assist_exam: String,
    pub preop_discussion_time: Option<DateTime>,
    pub postop_course_time: Option<DateTime>,
    pub daily_course_time: Option<DateTime>,
    pub daily_course_text: String,
    pub admission_dx: String,
    pub discharge_dx: String,
    pub plan_text: String,
    pub discharge_orders: String,
    pub course_through: String,
    pub meds: Vec<MedSpec>,
    pub lab_reports: Vec<LabReportSpec>,
    pub critical_value: String,
    pub critical_handling_time: Option<DateTime>,
    pub critical_handling_text: String,
    pub drop_critical_course: bool,
    pub drop_complaint: bool,
    pub drop_signature: String,
    pub blood_approval_time: Option<DateTime>,
    pub surgery: Option<SurgerySpec>,
    pub resident: String,
    pub attending: String,
    pub surgeon: String,
    pub assistants: Vec<String>,
}

impl Default for RecordSpec {
    fn default() -> Self {
        RecordSpec {
            record_id: String::new(),
            template_id: String::new(),
            template: JsonValue::Null,
            hospital_no: String::new(),
            name: String::new(),
            gender: String::new(),
            age: 0,
            department: String::new(),
            bed: 0,
            admission: None,
            discharge: None,
            hospital_days: 0,
            record_time: None,
            first_course_time: None,
            complaint: String::new(),
            hpi: String::new(),
            past_history: String::new(),
            pe: String::new(),
            assist_exam: String::new(),
            preop_discussion_time: None,
            postop_course_time: None,
            daily_course_time: None,
            daily_course_text: String::new(),
            admission_dx: String::new(),
            discharge_dx: String::new(),
            plan_text: String::new(),
            discharge_orders: String::new(),
            course_through: String::new(),
            meds: Vec::new(),
            lab_reports: Vec::new(),
            critical_value: String::new(),
            critical_handling_time: None,
            critical_handling_text: String::new(),
            drop_critical_course: false,
            drop_complaint: false,
            drop_signature: String::new(),
            blood_approval_time: None,
            surgery: None,
            resident: String::new(),
            attending: String::new(),
            surgeon: String::new(),
            assistants: Vec::new(),
        }
    }
}

fn base_date() -> DateTime {
    DateTime::new(2026, 1, 5, 8, 0).unwrap()
}

pub fn fmt_hm(dt: DateTime) -> String {
    dt.fmt_hm()
}

pub fn snap(dt: DateTime, minutes: i64, rng: &mut DetRng) -> DateTime {
    let moved = dt.add_minutes(minutes);
    moved.with_minute(rng.minute_slot())
}

fn fill(tpl: &str, vars: &[(String, String)]) -> String {
    let mut out = tpl.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{}}}", k), v);
    }
    out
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

fn range(v: &JsonValue, key: &str) -> (i64, i64) {
    let a = arr(v, key);
    let lo = a.first().and_then(|x| ji64(Some(x))).unwrap_or(0);
    let hi = a.get(1).and_then(|x| ji64(Some(x))).unwrap_or(0);
    (lo, hi)
}

fn arr_str(a: &[JsonValue]) -> Vec<String> {
    a.iter().map(|x| jstr(Some(x), "")).collect()
}

fn build_meds(
    rng: &mut DetRng,
    tpl: &JsonValue,
    admission: DateTime,
    discharge: DateTime,
    surgery: &Option<SurgerySpec>,
) -> Vec<MedSpec> {
    let meds_cfg = tpl.get("meds").cloned().unwrap_or(JsonValue::Null);
    let mut meds: Vec<MedSpec> = Vec::new();
    let antibiotics = arr(&meds_cfg, "antibiotics");
    if !antibiotics.is_empty() {
        let ab = rng.choice(antibiotics);
        meds.push(MedSpec {
            drug: sget(&ab, "drug"),
            dose: sget(&ab, "dose"),
            dose_unit: sget(&ab, "dose_unit"),
            route: sget(&ab, "route"),
            frequency: sget(&ab, "frequency"),
            longterm: true,
            is_antibiotic: true,
            antibiotic_level: sget(&ab, "level"),
            start: snap(admission, 90, rng),
            stop: Some(snap(discharge, -120, rng)),
            is_blood: false,
        });
        for extra in antibiotics {
            if sget(extra, "drug") == sget(&ab, "drug") {
                continue;
            }
            meds.push(MedSpec {
                drug: sget(extra, "drug"),
                dose: sget(extra, "dose"),
                dose_unit: sget(extra, "dose_unit"),
                route: sget(extra, "route"),
                frequency: sget(extra, "frequency"),
                longterm: true,
                is_antibiotic: true,
                antibiotic_level: sget(extra, "level"),
                start: snap(admission, 105, rng),
                stop: Some(snap(discharge, -120, rng)),
                is_blood: false,
            });
            break;
        }
    }
    for other in arr(&meds_cfg, "other") {
        meds.push(MedSpec {
            drug: sget(other, "drug"),
            dose: sget(other, "dose"),
            dose_unit: sget(other, "dose_unit"),
            route: sget(other, "route"),
            frequency: sget(other, "frequency"),
            longterm: true,
            is_antibiotic: false,
            antibiotic_level: String::new(),
            start: snap(admission, 120, rng),
            stop: Some(snap(discharge, -120, rng)),
            is_blood: false,
        });
    }
    if surgery.is_some() {
        for pre in arr(&meds_cfg, "preop_temp") {
            let surg = surgery.as_ref().unwrap();
            meds.push(MedSpec {
                drug: sget(pre, "drug"),
                dose: sget(pre, "dose"),
                dose_unit: sget(pre, "dose_unit"),
                route: sget(pre, "route"),
                frequency: sget(pre, "frequency"),
                longterm: false,
                is_antibiotic: false,
                antibiotic_level: String::new(),
                start: surg.start.unwrap().add_minutes(-30),
                stop: None,
                is_blood: false,
            });
        }
    }
    for solvent in arr(&meds_cfg, "solvents") {
        meds.push(MedSpec {
            drug: sget(solvent, "drug"),
            dose: sget(solvent, "dose"),
            dose_unit: sget(solvent, "dose_unit"),
            route: sget(solvent, "route"),
            frequency: String::new(),
            longterm: false,
            is_antibiotic: false,
            antibiotic_level: String::new(),
            start: snap(admission, 60, rng),
            stop: None,
            is_blood: false,
        });
    }
    if let Some(surg) = surgery {
        if surg.blood_used {
            meds.push(MedSpec {
                drug: surg.blood_drug.clone(),
                dose: surg.blood_dose.clone(),
                dose_unit: surg.blood_dose_unit.clone(),
                route: "静脉输注".to_string(),
                frequency: "术中一次".to_string(),
                longterm: false,
                is_antibiotic: false,
                antibiotic_level: String::new(),
                start: surg.start.unwrap(),
                stop: None,
                is_blood: true,
            });
        }
    }
    meds
}

#[allow(clippy::field_reassign_with_default)]
pub fn build_spec(
    tpl: &JsonValue,
    rng: &mut DetRng,
    hospital_seq: i64,
    record_id: &str,
    force_critical: Option<bool>,
    force_blood: Option<bool>,
) -> RecordSpec {
    let mut spec = RecordSpec::default();
    spec.record_id = record_id.to_string();
    spec.template_id = sget(tpl, "template_id");
    spec.template = tpl.clone();

    let name = rng.choice(&PATIENT_NAMES).to_string();
    let gender = rng.choice(&["男", "女"]).to_string();
    let age_range = range(tpl, "age_range");
    let age = rng.randint(age_range.0, age_range.1);
    let hour = 8 + rng.randint(0, 2) as u32;
    let minute = rng.minute_slot();
    let day_offset = hospital_seq * 2 + rng.randint(0, 1);
    let admission = base_date()
        .with_hour(hour)
        .with_minute(minute)
        .add_minutes(day_offset * 1440);

    let doctors_raw = rng.pick(&DOCTOR_NAMES, 4);
    let doctors: Vec<String> = doctors_raw.iter().map(|s| s.to_string()).collect();
    let resident = doctors[0].clone();
    let attending = doctors[1].clone();
    let surgeon = doctors[2].clone();
    let extra_doctor = doctors[3].clone();
    let others: Vec<String> = DOCTOR_NAMES
        .iter()
        .filter(|d| !doctors.iter().any(|x| x == *d))
        .map(|d| d.to_string())
        .collect();
    let assistant_extra = if !others.is_empty() {
        rng.choice(&others)
    } else {
        resident.clone()
    };
    let assistant_extra: String = assistant_extra;
    let assistant_names = vec![extra_doctor, assistant_extra];

    spec.hospital_no = format!("2026{:06}", 700000 + hospital_seq);
    spec.name = name;
    spec.gender = gender;
    spec.age = age;
    spec.department = sget(tpl, "department");
    spec.bed = rng.randint(1, 58);
    spec.admission = Some(admission);
    let rt_min = rng.randint(30, 120);
    spec.record_time = Some(snap(admission, rt_min, rng));
    let fc_min = rng.randint(60, 180);
    spec.first_course_time = Some(snap(admission, fc_min, rng));
    spec.resident = resident.clone();
    spec.attending = attending;
    spec.surgeon = surgeon.clone();
    spec.assistants = assistant_names.clone();

    let ddays = rng.randint(5, 8);
    spec.discharge = Some(snap(admission.add_minutes(ddays * 1440), 0, rng).with_hour(10));
    spec.hospital_days = spec.discharge.unwrap().date_days() - admission.date_days();
    let past_pool = arr_str(arr(tpl, "past_history_pool"));
    spec.past_history = rng.choice(&past_pool);
    spec.assist_exam = sget(tpl, "assist_tpl");

    let pool_d = rng.randint(1, 7);
    let pool_e = rng.randint(1, 12);
    let pool_h = rng.randint(6, 48);
    let pool_m = rng.randint(3, 24);
    let pool_v = rng.randint(0, 3);
    let pool_vars: Vec<(String, String)> = vec![
        ("d".to_string(), pool_d.to_string()),
        ("e".to_string(), pool_e.to_string()),
        ("h".to_string(), pool_h.to_string()),
        ("m".to_string(), pool_m.to_string()),
        ("v".to_string(), pool_v.to_string()),
    ];
    let pool_map = |k: &str| -> String {
        pool_vars
            .iter()
            .find(|(name, _)| name == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let complaints = arr(tpl, "complaints");
    let comp_cfg = rng.choice(complaints);
    let comp_keys: Vec<String> = match comp_cfg.get("vars") {
        Some(JsonValue::Object(pairs)) => pairs.iter().map(|(k, _)| k.clone()).collect(),
        _ => Vec::new(),
    };
    let comp_vars: Vec<(String, String)> =
        comp_keys.iter().map(|k| (k.clone(), pool_map(k))).collect();
    spec.complaint = fill(&sget(&comp_cfg, "tpl"), &comp_vars);

    let mut hpi_vars = pool_vars.clone();
    let temp_hi = rng.randint(37, 39);
    let temp_frac = rng.choice(&[2, 5, 8]);
    hpi_vars.push(("t".to_string(), format!("{}.{}", temp_hi, temp_frac)));
    spec.hpi = fill(&sget(tpl, "hpi_tpl"), &hpi_vars);

    let pe_t_hi = rng.randint(36, 38);
    let pe_t_frac = rng.choice(&[2, 5, 8]);
    let pe_p = rng.randint(72, 102);
    let pe_r = rng.randint(16, 22);
    let pe_sbp = rng.randint(105, 145);
    let pe_dbp = rng.randint(65, 92);
    let pe_vars: Vec<(String, String)> = vec![
        ("t".to_string(), format!("{}.{}", pe_t_hi, pe_t_frac)),
        ("p".to_string(), pe_p.to_string()),
        ("r".to_string(), pe_r.to_string()),
        ("sbp".to_string(), pe_sbp.to_string()),
        ("dbp".to_string(), pe_dbp.to_string()),
    ];
    spec.pe = fill(&sget(tpl, "pe_tpl"), &pe_vars);

    spec.admission_dx = sget(tpl, "admission_dx");
    let dis_pool = arr_str(arr(tpl, "discharge_dx_pool"));
    spec.discharge_dx = rng.choice(&dis_pool);
    spec.plan_text = tpl
        .get("first_course")
        .map(|x| sget(x, "plan_tpl"))
        .unwrap_or_default();
    spec.discharge_orders = sget(tpl, "discharge_orders");

    let crit_chance = tpl
        .get("critical_lab_chance")
        .and_then(|x| crate::util::jf64(Some(x)))
        .unwrap_or(0.0);
    let want_critical = match force_critical {
        Some(v) => v,
        None => rng.chance(crit_chance),
    };

    let surg_cfg = obj(tpl, "surgery").cloned();
    if let Some(surg_cfg) = surg_cfg {
        let start_range = range(&surg_cfg, "start_offset_min_range");
        let start_off = rng.randint(start_range.0, start_range.1);
        let start = snap(admission.add_minutes(start_off), 0, rng);
        let dur_range = range(&surg_cfg, "duration_min_range");
        let duration = rng.randint(dur_range.0, dur_range.1);
        let blood_variant = jbool(tpl.get("transfusion_variant"), false);
        let blood_used = match force_blood {
            Some(v) => v,
            None => {
                if blood_variant {
                    rng.chance(0.3)
                } else {
                    false
                }
            }
        };
        let blood = obj(tpl, "blood_product")
            .cloned()
            .unwrap_or(JsonValue::Null);
        let anesthesia_pool = arr_str(arr(&surg_cfg, "anesthesia_pool"));
        let finding_pool = arr_str(arr(&surg_cfg, "finding_pool"));
        let blood_ml_pool = arr_str(arr(&surg_cfg, "blood_ml_pool"));
        let anesthesia = rng.choice(&anesthesia_pool);
        let op_finding = rng.choice(&finding_pool);
        let blood_ml = rng.choice(&blood_ml_pool);
        let surgery = SurgerySpec {
            performed_name: sget(&surg_cfg, "name"),
            planned_name: sget(&surg_cfg, "name"),
            preop_dx: sget(&surg_cfg, "preop_dx"),
            postop_dx: spec.discharge_dx.clone(),
            start: Some(start),
            end: Some(start.add_minutes(duration)),
            duration_min: duration,
            surgeon: spec.surgeon.clone(),
            operator_signed_name: spec.surgeon.clone(),
            assistants: spec.assistants.clone(),
            anesthesia,
            incision: sget(&surg_cfg, "incision"),
            op_finding,
            blood_ml,
            blood_used,
            blood_approved: blood_used,
            blood_drug: sget(&blood, "drug"),
            blood_dose: sget(&blood, "dose"),
            blood_dose_unit: sget(&blood, "dose_unit"),
        };
        let preop_off = rng.randint(120, 240);
        spec.preop_discussion_time = Some(snap(start.add_minutes(-preop_off), 0, rng));
        let postop_off = rng.randint(30, 90);
        spec.postop_course_time = Some(snap(
            start.add_minutes(duration).add_minutes(postop_off),
            0,
            rng,
        ));
        let dis_off = rng.randint(2880, 4320);
        spec.discharge = Some(snap(start.add_minutes(duration + dis_off), 0, rng).with_hour(10));
        spec.hospital_days = spec.discharge.unwrap().date_days() - admission.date_days();
        let daily_off = rng.randint(30, 180);
        spec.daily_course_time = Some(snap(start.add_minutes(1440 + daily_off), 0, rng));
        if surgery.blood_used && surgery.blood_approved {
            let bl_off = rng.randint(60, 120);
            spec.blood_approval_time = Some(snap(
                start.add_minutes(duration).add_minutes(bl_off),
                0,
                rng,
            ));
        }
        spec.surgery = Some(surgery);
    } else {
        let daily_off = rng.randint(30, 240);
        spec.daily_course_time = Some(snap(
            admission.add_minutes(2 * 1440).add_minutes(daily_off),
            0,
            rng,
        ));
    }
    let daily_pool = arr_str(arr(tpl, "daily_course_pool"));
    spec.daily_course_text = rng.choice(&daily_pool);

    // 危急值：报告时间与 critical_category 报告对齐，处置病程在报告后 30 分钟
    let crit_category = sget(tpl, "critical_category");
    let crit_item = sget(tpl, "critical_item");
    let mut crit_value = String::new();
    let mut crit_time: Option<DateTime> = None;
    if want_critical {
        for entry in arr(tpl, "labs") {
            if sget(entry, "category") == crit_category {
                let ro = range(entry, "report_offset_min");
                let off = rng.randint(ro.0, ro.1);
                crit_time = Some(snap(admission.add_minutes(off), 0, rng));
                for item in arr(entry, "items") {
                    if sget(item, "item") == crit_item && !arr(item, "critical_pool").is_empty() {
                        let pool = arr_str(arr(item, "critical_pool"));
                        crit_value = rng.choice(&pool);
                    }
                }
            }
        }
        spec.critical_handling_time = crit_time.map(|ct| snap(ct.add_minutes(30), 0, rng));
        let v = if crit_value.is_empty() {
            "2.8".to_string()
        } else {
            crit_value.clone()
        };
        spec.critical_handling_text = sget(tpl, "critical_handling_tpl").replace("{v}", &v);
    }
    spec.critical_value = crit_value.clone();

    for entry in arr(tpl, "labs") {
        let report_time =
            if want_critical && sget(entry, "category") == crit_category && crit_time.is_some() {
                crit_time
            } else {
                let ro = range(entry, "report_offset_min");
                let off = rng.randint(ro.0, ro.1);
                Some(snap(admission.add_minutes(off), 0, rng))
            };
        let mut report = LabReportSpec {
            category: sget(entry, "category"),
            report_time,
            items: Vec::new(),
        };
        for item in arr(entry, "items") {
            let item_name = sget(item, "item");
            if want_critical
                && sget(entry, "category") == crit_category
                && item_name == crit_item
                && !arr(item, "critical_pool").is_empty()
            {
                report.items.push(LabItemSpec {
                    item: item_name,
                    value: Some(crit_value.clone()),
                    value_text: None,
                    unit: sget(item, "unit"),
                    flag: "↓".to_string(),
                    critical: true,
                    ref_: sget(item, "ref"),
                });
            } else if item.get("value_text_pool").is_some() {
                let pool = arr_str(arr(item, "value_text_pool"));
                let vt = rng.choice(&pool);
                report.items.push(LabItemSpec {
                    item: item_name,
                    value: None,
                    value_text: Some(vt),
                    unit: String::new(),
                    flag: "正常".to_string(),
                    critical: false,
                    ref_: String::new(),
                });
            } else {
                let pool = arr_str(arr(item, "pool"));
                let val = rng.choice(&pool);
                report.items.push(LabItemSpec {
                    item: item_name,
                    value: Some(val),
                    value_text: None,
                    unit: sget(item, "unit"),
                    flag: sget(item, "flag"),
                    critical: false,
                    ref_: sget(item, "ref"),
                });
            }
        }
        spec.lab_reports.push(report);
    }

    let discharge = spec.discharge.unwrap();
    spec.meds = build_meds(rng, tpl, admission, discharge, &spec.surgery);
    let _ = py_strip("");
    spec
}
