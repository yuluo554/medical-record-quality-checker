//! datagen：合成病历生成器（固定 seed 位级可复现）。

pub mod inject;
pub mod render;
pub mod rng;
pub mod spec;
pub mod verify;

use std::path::Path;

use organ_core::exit::OrganError;
use organ_core::json::JsonValue;

use crate::datagen::inject::{apply_injection, injection_meta, INJECTION_ORDER};
use crate::datagen::render::{part_filename, render_record, RenderedRecord};
use crate::datagen::rng::DetRng;
use crate::datagen::spec::{build_spec, load_templates, TEMPLATE_ORDER};

pub const DEFECTS_NOTES: &str = "评测按文档全部非 pass 集合对账；defect_id 与 M3 规则、M4 基准三方共用（plan/04 §7），不得单方改名。defects 仅主注入；同一注入隐含的其余结论记 also_expect。";

fn next_seed(master: &mut DetRng) -> i64 {
    master.randint(10_000_000, 1_000_000_000)
}

fn find_template(templates: &[(String, JsonValue)], tid: &str) -> JsonValue {
    templates
        .iter()
        .find(|(id, _)| id == tid)
        .map(|(_, t)| t.clone())
        .expect("template id must exist")
}

fn write_text(path: &Path, text: &str) -> Result<(), OrganError> {
    std::fs::write(path, text.as_bytes())
        .map_err(|e| organ_core::io::py_os_error(&path.to_string_lossy(), &e))
}

/// 落盘一份记录：部件 txt（文件名固定 ASCII）+ truth.json（+ defects.json）。
pub fn write_record(
    record_dir: &Path,
    rendered: &RenderedRecord,
    template_id: &str,
    seed: i64,
    defects: Option<&[JsonValue]>,
) -> Result<(), OrganError> {
    std::fs::create_dir_all(record_dir)
        .map_err(|e| organ_core::io::py_os_error(&record_dir.to_string_lossy(), &e))?;
    for (part, text) in &rendered.parts {
        let path = record_dir.join(part_filename(part));
        write_text(&path, text)?;
    }
    let truth_text = format!("{}\n", rendered.card.to_json().to_python());
    write_text(&record_dir.join("truth.json"), &truth_text)?;
    if let Some(list) = defects {
        let record_id = record_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let payload = JsonValue::obj(vec![
            ("record_id", JsonValue::str(record_id)),
            ("template_id", JsonValue::str(template_id)),
            ("clean_pair", JsonValue::Bool(list.is_empty())),
            ("seed", JsonValue::Int(seed)),
            ("defects", JsonValue::Array(list.to_vec())),
            ("notes", JsonValue::str(DEFECTS_NOTES)),
        ]);
        let defects_text = format!("{}\n", payload.to_python());
        write_text(&record_dir.join("defects.json"), &defects_text)?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CleanSummary {
    pub out: String,
    pub count: i64,
    pub seed: i64,
    pub per_disease: Vec<(String, i64)>,
}

/// 干净合成病历集：count 按 3 病种轮转均分。
pub fn generate_clean(out_dir: &str, count: i64, seed: i64) -> Result<CleanSummary, OrganError> {
    let templates = load_templates();
    let mut master = DetRng::new(seed);
    let mut per_disease: Vec<(String, i64)> = Vec::new();
    for (idx, i) in (0..count).enumerate() {
        let hospital_seq = idx as i64;
        let tid = TEMPLATE_ORDER[(i % 3) as usize];
        let n = i / 3 + 1;
        let record_id = format!("{}_{:03}", tid, n);
        let tpl = find_template(&templates, tid);
        let seed_i = next_seed(&mut master);
        let spec = build_spec(
            &tpl,
            &mut DetRng::new(seed_i),
            hospital_seq,
            &record_id,
            None,
            None,
        );
        let rendered = render_record(&spec);
        write_record(
            &Path::new(out_dir).join(&record_id),
            &rendered,
            tid,
            seed,
            None,
        )?;
        if let Some(slot) = per_disease.iter_mut().find(|(k, _)| k == tid) {
            slot.1 += 1;
        } else {
            per_disease.push((tid.to_string(), 1));
        }
    }
    Ok(CleanSummary {
        out: out_dir.to_string(),
        count,
        seed,
        per_disease,
    })
}

#[derive(Debug, Clone)]
pub struct PairedSummary {
    pub out: String,
    pub seed: i64,
    pub per_defect: i64,
    pub defect_records: Vec<(String, i64)>,
    pub clean_controls: i64,
    pub controls: Vec<(String, i64)>,
}

/// 注入缺陷配对集：每个缺陷 ID ≥per_defect 份 + 干净对照 clean_controls 份。
pub fn generate_paired(
    out_dir: &str,
    per_defect: i64,
    clean_controls: i64,
    seed: i64,
) -> Result<PairedSummary, OrganError> {
    let templates = load_templates();
    let mut master = DetRng::new(seed);
    let mut hospital_seq = 0i64;
    let mut made: Vec<(String, i64)> = Vec::new();
    for defect_id in INJECTION_ORDER {
        let meta = injection_meta(defect_id).expect("registered injection");
        for k in 1..=per_defect {
            let tid = meta.diseases[((k - 1) as usize) % meta.diseases.len()];
            let record_id = format!("defect_{}_{:02}", defect_id, k);
            let tpl = find_template(&templates, tid);
            let seed_i = next_seed(&mut master);
            let mut spec = build_spec(
                &tpl,
                &mut DetRng::new(seed_i),
                hospital_seq,
                &record_id,
                None,
                None,
            );
            hospital_seq += 1;
            let seed_j = next_seed(&mut master);
            let params =
                match apply_injection(defect_id, &mut spec, &tpl, &mut DetRng::new(seed_j), k) {
                    None => {
                        return Err(OrganError::new(
                            1,
                            "KeyError",
                            format!("未注册的缺陷 ID：{}", defect_id),
                        ))
                    }
                    Some(r) => r?,
                };
            let rendered = render_record(&spec);
            let defect_entry = JsonValue::obj(vec![
                ("defect_id", JsonValue::str(defect_id)),
                ("rule_id", JsonValue::str(defect_id)),
                ("channel", JsonValue::str(meta.channel)),
                ("check_type", JsonValue::str(meta.check_type)),
                ("description", JsonValue::str(meta.description)),
                ("expect_status", JsonValue::str("fail")),
                (
                    "also_expect",
                    JsonValue::Array(
                        meta.also_expect
                            .iter()
                            .map(|s| JsonValue::str(*s))
                            .collect(),
                    ),
                ),
                ("params", params),
            ]);
            write_record(
                &Path::new(out_dir).join(&record_id),
                &rendered,
                tid,
                seed,
                Some(&[defect_entry]),
            )?;
            if let Some(slot) = made.iter_mut().find(|(k, _)| k == defect_id) {
                slot.1 += 1;
            } else {
                made.push((defect_id.to_string(), 1));
            }
        }
    }
    let mut controls: Vec<(String, i64)> = Vec::new();
    for i in 0..clean_controls {
        let tid = TEMPLATE_ORDER[(i % 3) as usize];
        let idx = i / 3 + 1;
        let record_id = format!("ctrl_{}_{:02}", tid, idx);
        let force_blood = if tid == "gallstone" {
            Some(idx % 2 == 0)
        } else {
            None
        };
        let tpl = find_template(&templates, tid);
        let seed_i = next_seed(&mut master);
        let spec = build_spec(
            &tpl,
            &mut DetRng::new(seed_i),
            hospital_seq,
            &record_id,
            None,
            force_blood,
        );
        hospital_seq += 1;
        let rendered = render_record(&spec);
        write_record(
            &Path::new(out_dir).join(&record_id),
            &rendered,
            tid,
            seed,
            Some(&[]),
        )?;
        if let Some(slot) = controls.iter_mut().find(|(k, _)| k == tid) {
            slot.1 += 1;
        } else {
            controls.push((tid.to_string(), 1));
        }
    }
    Ok(PairedSummary {
        out: out_dir.to_string(),
        seed,
        per_defect,
        defect_records: made,
        clean_controls,
        controls,
    })
}

pub use verify::{verify_dataset, verify_record_dir, VerifyResult};
