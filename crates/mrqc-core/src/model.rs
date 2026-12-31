//! 病历参数卡：统一中间表示（record card IR）——mirrors legacy `mrqc.models.card`.

use organ_core::exit::OrganError;
use organ_core::json::{py_float_repr, JsonValue};

use crate::util::{jget, jstr, py_eq};

#[derive(Clone, Debug, PartialEq)]
pub struct Evidence {
    pub part: String,
    pub quote: String,
}

impl Evidence {
    pub fn new(part: impl Into<String>, quote: impl Into<String>) -> Evidence {
        Evidence {
            part: part.into(),
            quote: quote.into(),
        }
    }

    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("part", JsonValue::str(self.part.clone())),
            ("quote", JsonValue::str(self.quote.clone())),
        ])
    }

    pub fn from_json(v: &JsonValue) -> Evidence {
        Evidence {
            part: jstr(v.get("part"), ""),
            quote: jstr(v.get("quote"), ""),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldValue {
    pub value: JsonValue,
    pub unit: String,
    pub confidence: f64,
    pub evidence: Vec<Evidence>,
}

impl FieldValue {
    pub fn new(
        value: JsonValue,
        unit: impl Into<String>,
        confidence: f64,
        evidence: Vec<Evidence>,
    ) -> Result<FieldValue, OrganError> {
        if !(0.0..=1.0).contains(&confidence) {
            return Err(OrganError::value_error(format!(
                "confidence 必须在 [0, 1] 内，收到 {}",
                py_float_repr(confidence)
            )));
        }
        Ok(FieldValue {
            value,
            unit: unit.into(),
            confidence,
            evidence,
        })
    }

    /// Simple wrapper used in tests: confidence 1.0, no unit/evidence.
    pub fn of(value: JsonValue) -> FieldValue {
        FieldValue {
            value,
            unit: String::new(),
            confidence: 1.0,
            evidence: Vec::new(),
        }
    }

    pub fn with_evidence(value: JsonValue, part: &str, quote: &str) -> FieldValue {
        FieldValue {
            value,
            unit: String::new(),
            confidence: 1.0,
            evidence: vec![Evidence::new(part, quote)],
        }
    }

    pub fn fv1(
        value: JsonValue,
        part: &str,
        quote: &str,
        unit: &str,
        confidence: f64,
    ) -> FieldValue {
        FieldValue {
            value,
            unit: unit.to_string(),
            confidence,
            evidence: vec![Evidence::new(part, quote)],
        }
    }

    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("value", self.value.clone()),
            ("unit", JsonValue::str(self.unit.clone())),
            ("confidence", JsonValue::Float(self.confidence)),
            (
                "evidence",
                JsonValue::Array(self.evidence.iter().map(|e| e.to_json()).collect()),
            ),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<FieldValue, OrganError> {
        let value = d.get("value").cloned().unwrap_or(JsonValue::Null);
        let unit = jstr(d.get("unit"), "");
        let confidence = match d.get("confidence") {
            None => 1.0,
            Some(v) => match v {
                JsonValue::Int(i) => *i as f64,
                JsonValue::Float(f) => *f,
                JsonValue::Bool(b) => {
                    if *b {
                        1.0
                    } else {
                        0.0
                    }
                }
                JsonValue::Str(s) => s.trim().parse::<f64>().map_err(|_| {
                    OrganError::value_error(format!(
                        "could not convert string to float: {}",
                        organ_core::json::py_repr_str(s)
                    ))
                })?,
                _ => {
                    return Err(OrganError::value_error(
                        "float() argument must be a string or a real number",
                    ))
                }
            },
        };
        let mut evidence = Vec::new();
        if let Some(JsonValue::Array(items)) = d.get("evidence") {
            for e in items {
                evidence.push(Evidence::from_json(e));
            }
        }
        FieldValue::new(value, unit, confidence, evidence)
    }
}

fn opt_fv(d: Option<&JsonValue>) -> Result<Option<FieldValue>, OrganError> {
    match d {
        None => Ok(None),
        Some(JsonValue::Null) => Ok(None),
        Some(v) => Ok(Some(FieldValue::from_json(v)?)),
    }
}

fn opt_fv_list(d: Option<&JsonValue>) -> Result<Vec<FieldValue>, OrganError> {
    let mut out = Vec::new();
    if let Some(JsonValue::Array(items)) = d {
        for x in items {
            out.push(FieldValue::from_json(x)?);
        }
    }
    Ok(out)
}

fn fv_json(v: &Option<FieldValue>) -> JsonValue {
    match v {
        Some(fv) => fv.to_json(),
        None => JsonValue::Null,
    }
}

fn obj_get<'a>(d: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    if d.as_object().is_some() {
        jget(d, key)
    } else {
        None
    }
}

pub fn mk_fv_no_evidence(value: JsonValue) -> FieldValue {
    FieldValue {
        value,
        unit: String::new(),
        confidence: 1.0,
        evidence: Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct PatientInfo {
    pub name: Option<FieldValue>,
    pub gender: Option<FieldValue>,
    pub age: Option<FieldValue>,
    pub department: Option<FieldValue>,
    pub bed: Option<FieldValue>,
    pub admission_date: Option<FieldValue>,
    pub discharge_date: Option<FieldValue>,
    pub hospital_days: Option<FieldValue>,
}

impl PatientInfo {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("name", fv_json(&self.name)),
            ("gender", fv_json(&self.gender)),
            ("age", fv_json(&self.age)),
            ("department", fv_json(&self.department)),
            ("bed", fv_json(&self.bed)),
            ("admission_date", fv_json(&self.admission_date)),
            ("discharge_date", fv_json(&self.discharge_date)),
            ("hospital_days", fv_json(&self.hospital_days)),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<PatientInfo, OrganError> {
        Ok(PatientInfo {
            name: opt_fv(obj_get(d, "name"))?,
            gender: opt_fv(obj_get(d, "gender"))?,
            age: opt_fv(obj_get(d, "age"))?,
            department: opt_fv(obj_get(d, "department"))?,
            bed: opt_fv(obj_get(d, "bed"))?,
            admission_date: opt_fv(obj_get(d, "admission_date"))?,
            discharge_date: opt_fv(obj_get(d, "discharge_date"))?,
            hospital_days: opt_fv(obj_get(d, "hospital_days"))?,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnosis {
    pub type_: String,
    pub name: Option<FieldValue>,
    pub icd10: Option<FieldValue>,
}

impl Diagnosis {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("type", JsonValue::str(self.type_.clone())),
            ("name", fv_json(&self.name)),
            ("icd10", fv_json(&self.icd10)),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<Diagnosis, OrganError> {
        Ok(Diagnosis {
            type_: jstr(obj_get(d, "type"), ""),
            name: opt_fv(obj_get(d, "name"))?,
            icd10: opt_fv(obj_get(d, "icd10"))?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Surgery {
    pub name: Option<FieldValue>,
    pub start_time: Option<FieldValue>,
    pub duration_min: Option<FieldValue>,
    pub surgeon: Option<FieldValue>,
    pub assistants: Vec<FieldValue>,
    pub anesthesia: Option<FieldValue>,
    pub incision_healing: Option<FieldValue>,
}

impl Surgery {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("name", fv_json(&self.name)),
            ("start_time", fv_json(&self.start_time)),
            ("duration_min", fv_json(&self.duration_min)),
            ("surgeon", fv_json(&self.surgeon)),
            (
                "assistants",
                JsonValue::Array(self.assistants.iter().map(|a| a.to_json()).collect()),
            ),
            ("anesthesia", fv_json(&self.anesthesia)),
            ("incision_healing", fv_json(&self.incision_healing)),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<Surgery, OrganError> {
        Ok(Surgery {
            name: opt_fv(obj_get(d, "name"))?,
            start_time: opt_fv(obj_get(d, "start_time"))?,
            duration_min: opt_fv(obj_get(d, "duration_min"))?,
            surgeon: opt_fv(obj_get(d, "surgeon"))?,
            assistants: opt_fv_list(obj_get(d, "assistants"))?,
            anesthesia: opt_fv(obj_get(d, "anesthesia"))?,
            incision_healing: opt_fv(obj_get(d, "incision_healing"))?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MedicationOrder {
    pub drug_name: Option<FieldValue>,
    pub dose: Option<FieldValue>,
    pub dose_unit: Option<FieldValue>,
    pub route: Option<FieldValue>,
    pub frequency: Option<FieldValue>,
    pub start_time: Option<FieldValue>,
    pub stop_time: Option<FieldValue>,
    pub is_antibiotic: Option<FieldValue>,
    pub antibiotic_level: Option<FieldValue>,
    pub purpose: Option<FieldValue>,
}

impl MedicationOrder {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("drug_name", fv_json(&self.drug_name)),
            ("dose", fv_json(&self.dose)),
            ("dose_unit", fv_json(&self.dose_unit)),
            ("route", fv_json(&self.route)),
            ("frequency", fv_json(&self.frequency)),
            ("start_time", fv_json(&self.start_time)),
            ("stop_time", fv_json(&self.stop_time)),
            ("is_antibiotic", fv_json(&self.is_antibiotic)),
            ("antibiotic_level", fv_json(&self.antibiotic_level)),
            ("purpose", fv_json(&self.purpose)),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<MedicationOrder, OrganError> {
        Ok(MedicationOrder {
            drug_name: opt_fv(obj_get(d, "drug_name"))?,
            dose: opt_fv(obj_get(d, "dose"))?,
            dose_unit: opt_fv(obj_get(d, "dose_unit"))?,
            route: opt_fv(obj_get(d, "route"))?,
            frequency: opt_fv(obj_get(d, "frequency"))?,
            start_time: opt_fv(obj_get(d, "start_time"))?,
            stop_time: opt_fv(obj_get(d, "stop_time"))?,
            is_antibiotic: opt_fv(obj_get(d, "is_antibiotic"))?,
            antibiotic_level: opt_fv(obj_get(d, "antibiotic_level"))?,
            purpose: opt_fv(obj_get(d, "purpose"))?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct LabResult {
    pub item_name: Option<FieldValue>,
    pub value: Option<FieldValue>,
    pub value_text: Option<FieldValue>,
    pub unit: Option<FieldValue>,
    pub abnormal_flag: Option<FieldValue>,
    pub is_critical: Option<FieldValue>,
    pub report_time: Option<FieldValue>,
}

impl LabResult {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("item_name", fv_json(&self.item_name)),
            ("value", fv_json(&self.value)),
            ("value_text", fv_json(&self.value_text)),
            ("unit", fv_json(&self.unit)),
            ("abnormal_flag", fv_json(&self.abnormal_flag)),
            ("is_critical", fv_json(&self.is_critical)),
            ("report_time", fv_json(&self.report_time)),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<LabResult, OrganError> {
        Ok(LabResult {
            item_name: opt_fv(obj_get(d, "item_name"))?,
            value: opt_fv(obj_get(d, "value"))?,
            value_text: opt_fv(obj_get(d, "value_text"))?,
            unit: opt_fv(obj_get(d, "unit"))?,
            abnormal_flag: opt_fv(obj_get(d, "abnormal_flag"))?,
            is_critical: opt_fv(obj_get(d, "is_critical"))?,
            report_time: opt_fv(obj_get(d, "report_time"))?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TimelineEvent {
    pub event: String,
    pub time: Option<FieldValue>,
    pub source_part: String,
    pub detail: String,
}

impl TimelineEvent {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("event", JsonValue::str(self.event.clone())),
            ("time", fv_json(&self.time)),
            ("source_part", JsonValue::str(self.source_part.clone())),
            ("detail", JsonValue::str(self.detail.clone())),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<TimelineEvent, OrganError> {
        Ok(TimelineEvent {
            event: jstr(obj_get(d, "event"), ""),
            time: opt_fv(obj_get(d, "time"))?,
            source_part: jstr(obj_get(d, "source_part"), ""),
            detail: jstr(obj_get(d, "detail"), ""),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Signature {
    pub role: String,
    pub name: Option<FieldValue>,
    pub date: Option<FieldValue>,
}

impl Signature {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("role", JsonValue::str(self.role.clone())),
            ("name", fv_json(&self.name)),
            ("date", fv_json(&self.date)),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<Signature, OrganError> {
        Ok(Signature {
            role: jstr(obj_get(d, "role"), ""),
            name: opt_fv(obj_get(d, "name"))?,
            date: opt_fv(obj_get(d, "date"))?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct RecordCard {
    pub patient: PatientInfo,
    pub diagnoses: Vec<Diagnosis>,
    pub surgeries: Vec<Surgery>,
    pub medications: Vec<MedicationOrder>,
    pub labs: Vec<LabResult>,
    pub timeline: Vec<TimelineEvent>,
    pub signatures: Vec<Signature>,
    pub parse_warnings: Vec<String>,
}

impl RecordCard {
    pub fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("patient", self.patient.to_json()),
            (
                "diagnoses",
                JsonValue::Array(self.diagnoses.iter().map(|x| x.to_json()).collect()),
            ),
            (
                "surgeries",
                JsonValue::Array(self.surgeries.iter().map(|x| x.to_json()).collect()),
            ),
            (
                "medications",
                JsonValue::Array(self.medications.iter().map(|x| x.to_json()).collect()),
            ),
            (
                "labs",
                JsonValue::Array(self.labs.iter().map(|x| x.to_json()).collect()),
            ),
            (
                "timeline",
                JsonValue::Array(self.timeline.iter().map(|x| x.to_json()).collect()),
            ),
            (
                "signatures",
                JsonValue::Array(self.signatures.iter().map(|x| x.to_json()).collect()),
            ),
            (
                "parse_warnings",
                JsonValue::Array(
                    self.parse_warnings
                        .iter()
                        .map(|w| JsonValue::str(w.clone()))
                        .collect(),
                ),
            ),
        ])
    }

    pub fn from_json(d: &JsonValue) -> Result<RecordCard, OrganError> {
        let list = |key: &str| -> Vec<&JsonValue> {
            match obj_get(d, key) {
                Some(JsonValue::Array(items)) => items.iter().collect(),
                _ => Vec::new(),
            }
        };
        let mut card = RecordCard::default();
        let patient = obj_get(d, "patient").cloned().unwrap_or(JsonValue::Null);
        card.patient = PatientInfo::from_json(&patient)?;
        for x in list("diagnoses") {
            card.diagnoses.push(Diagnosis::from_json(x)?);
        }
        for x in list("surgeries") {
            card.surgeries.push(Surgery::from_json(x)?);
        }
        for x in list("medications") {
            card.medications.push(MedicationOrder::from_json(x)?);
        }
        for x in list("labs") {
            card.labs.push(LabResult::from_json(x)?);
        }
        for x in list("timeline") {
            card.timeline.push(TimelineEvent::from_json(x)?);
        }
        for x in list("signatures") {
            card.signatures.push(Signature::from_json(x)?);
        }
        if let Some(JsonValue::Array(items)) = obj_get(d, "parse_warnings") {
            for w in items {
                card.parse_warnings.push(jstr(Some(w), ""));
            }
        }
        Ok(card)
    }

    /// Leaf accessor used by the LLM fallback pipeline (white-listed FieldValue leaves only).
    pub fn get_leaf(&self, section: &str, index: Option<usize>, leaf: &str) -> Option<&FieldValue> {
        match section {
            "patient" => match leaf {
                "name" => self.patient.name.as_ref(),
                "gender" => self.patient.gender.as_ref(),
                "age" => self.patient.age.as_ref(),
                "department" => self.patient.department.as_ref(),
                "bed" => self.patient.bed.as_ref(),
                "admission_date" => self.patient.admission_date.as_ref(),
                "discharge_date" => self.patient.discharge_date.as_ref(),
                "hospital_days" => self.patient.hospital_days.as_ref(),
                _ => None,
            },
            "diagnoses" => {
                let d = self.diagnoses.get(index?)?;
                match leaf {
                    "name" => d.name.as_ref(),
                    "icd10" => d.icd10.as_ref(),
                    _ => None,
                }
            }
            "surgeries" => {
                let s = self.surgeries.get(index?)?;
                match leaf {
                    "name" => s.name.as_ref(),
                    "start_time" => s.start_time.as_ref(),
                    "duration_min" => s.duration_min.as_ref(),
                    "surgeon" => s.surgeon.as_ref(),
                    "anesthesia" => s.anesthesia.as_ref(),
                    "incision_healing" => s.incision_healing.as_ref(),
                    _ => None,
                }
            }
            "medications" => {
                let m = self.medications.get(index?)?;
                match leaf {
                    "drug_name" => m.drug_name.as_ref(),
                    "dose" => m.dose.as_ref(),
                    "dose_unit" => m.dose_unit.as_ref(),
                    "route" => m.route.as_ref(),
                    "frequency" => m.frequency.as_ref(),
                    "start_time" => m.start_time.as_ref(),
                    "stop_time" => m.stop_time.as_ref(),
                    "is_antibiotic" => m.is_antibiotic.as_ref(),
                    "antibiotic_level" => m.antibiotic_level.as_ref(),
                    "purpose" => m.purpose.as_ref(),
                    _ => None,
                }
            }
            "labs" => {
                let l = self.labs.get(index?)?;
                match leaf {
                    "item_name" => l.item_name.as_ref(),
                    "value" => l.value.as_ref(),
                    "value_text" => l.value_text.as_ref(),
                    "unit" => l.unit.as_ref(),
                    "abnormal_flag" => l.abnormal_flag.as_ref(),
                    "is_critical" => l.is_critical.as_ref(),
                    "report_time" => l.report_time.as_ref(),
                    _ => None,
                }
            }
            "signatures" => {
                let s = self.signatures.get(index?)?;
                match leaf {
                    "name" => s.name.as_ref(),
                    "date" => s.date.as_ref(),
                    _ => None,
                }
            }
            "timeline" => {
                let t = self.timeline.get(index?)?;
                match leaf {
                    "time" => t.time.as_ref(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn slot(
        &mut self,
        section: &str,
        index: Option<usize>,
        leaf: &str,
    ) -> Option<&mut Option<FieldValue>> {
        match section {
            "patient" => match leaf {
                "name" => Some(&mut self.patient.name),
                "gender" => Some(&mut self.patient.gender),
                "age" => Some(&mut self.patient.age),
                "department" => Some(&mut self.patient.department),
                "bed" => Some(&mut self.patient.bed),
                "admission_date" => Some(&mut self.patient.admission_date),
                "discharge_date" => Some(&mut self.patient.discharge_date),
                "hospital_days" => Some(&mut self.patient.hospital_days),
                _ => None,
            },
            "diagnoses" => {
                let d = self.diagnoses.get_mut(index?)?;
                match leaf {
                    "name" => Some(&mut d.name),
                    "icd10" => Some(&mut d.icd10),
                    _ => None,
                }
            }
            "surgeries" => {
                let s = self.surgeries.get_mut(index?)?;
                match leaf {
                    "name" => Some(&mut s.name),
                    "start_time" => Some(&mut s.start_time),
                    "duration_min" => Some(&mut s.duration_min),
                    "surgeon" => Some(&mut s.surgeon),
                    "anesthesia" => Some(&mut s.anesthesia),
                    "incision_healing" => Some(&mut s.incision_healing),
                    _ => None,
                }
            }
            "medications" => {
                let m = self.medications.get_mut(index?)?;
                match leaf {
                    "drug_name" => Some(&mut m.drug_name),
                    "dose" => Some(&mut m.dose),
                    "dose_unit" => Some(&mut m.dose_unit),
                    "route" => Some(&mut m.route),
                    "frequency" => Some(&mut m.frequency),
                    "start_time" => Some(&mut m.start_time),
                    "stop_time" => Some(&mut m.stop_time),
                    "is_antibiotic" => Some(&mut m.is_antibiotic),
                    "antibiotic_level" => Some(&mut m.antibiotic_level),
                    "purpose" => Some(&mut m.purpose),
                    _ => None,
                }
            }
            "labs" => {
                let l = self.labs.get_mut(index?)?;
                match leaf {
                    "item_name" => Some(&mut l.item_name),
                    "value" => Some(&mut l.value),
                    "value_text" => Some(&mut l.value_text),
                    "unit" => Some(&mut l.unit),
                    "abnormal_flag" => Some(&mut l.abnormal_flag),
                    "is_critical" => Some(&mut l.is_critical),
                    "report_time" => Some(&mut l.report_time),
                    _ => None,
                }
            }
            "signatures" => {
                let s = self.signatures.get_mut(index?)?;
                match leaf {
                    "name" => Some(&mut s.name),
                    "date" => Some(&mut s.date),
                    _ => None,
                }
            }
            "timeline" => {
                let t = self.timeline.get_mut(index?)?;
                match leaf {
                    "time" => Some(&mut t.time),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Write back an LLM-verified value (value + verbatim evidence + confidence).
    pub fn set_leaf(
        &mut self,
        section: &str,
        index: Option<usize>,
        leaf: &str,
        value: JsonValue,
        evidence: Vec<Evidence>,
        confidence: f64,
    ) -> bool {
        if let Some(slot) = self.slot(section, index, leaf) {
            let mut fv = slot
                .clone()
                .unwrap_or_else(|| mk_fv_no_evidence(JsonValue::Null));
            fv.value = value;
            fv.evidence = evidence;
            fv.confidence = confidence;
            *slot = Some(fv);
            true
        } else {
            false
        }
    }
}

/// Used by the parser helpers to construct a FieldValue with one evidence.
pub fn fv_one(value: JsonValue, part: &str, quote: &str) -> FieldValue {
    FieldValue {
        value,
        unit: String::new(),
        confidence: 1.0,
        evidence: vec![Evidence::new(part, quote)],
    }
}

pub fn fv_tag(value: JsonValue, unit: &str, part: &str, quote: &str) -> FieldValue {
    FieldValue {
        value,
        unit: unit.to_string(),
        confidence: 1.0,
        evidence: vec![Evidence::new(part, quote)],
    }
}

pub fn fv_conf(value: JsonValue, confidence: f64, part: &str, quote: &str) -> FieldValue {
    FieldValue {
        value,
        unit: String::new(),
        confidence,
        evidence: vec![Evidence::new(part, quote)],
    }
}

/// Convenience: FieldValue value or Null.
pub fn fv_value(fv: &Option<FieldValue>) -> JsonValue {
    match fv {
        Some(f) => f.value.clone(),
        None => JsonValue::Null,
    }
}

/// Convenience: first evidence of a FieldValue.
pub fn fv_quote(fv: &Option<FieldValue>) -> Option<Evidence> {
    fv.as_ref().and_then(|f| f.evidence.first().cloned())
}

/// Same as `fv_value` on a plain FieldValue.
pub fn val_of(fv: &FieldValue) -> &JsonValue {
    &fv.value
}

/// Python `_val(fv) or ""` as string for template context (truthy -> str, else "").
#[allow(dead_code)]
pub fn fv_truthy_str(fv: &Option<FieldValue>) -> String {
    match fv {
        Some(f) if f.value.truthy() => crate::util::pystr(&f.value),
        _ => String::new(),
    }
}

/// Python `_val(fv) == other` helper on JSON values.
#[allow(dead_code)]
pub fn fv_eq_str(fv: &Option<FieldValue>, other: &str) -> bool {
    match fv {
        Some(f) => py_eq(&f.value, &JsonValue::str(other)),
        None => false,
    }
}
