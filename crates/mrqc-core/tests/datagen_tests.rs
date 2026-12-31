//! datagen 测试（port of tests/test_datagen.py）：确定性 RNG、位级可复现、truth 对账、缺陷 ID 表契约、仓内数据集 DoD。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mrqc_core::datagen::inject::{INJECTIONS, INJECTION_ORDER};
use mrqc_core::datagen::rng::DetRng;
use mrqc_core::datagen::spec::TEMPLATE_FILES;
use mrqc_core::datagen::{generate_clean, generate_paired, verify_dataset};
use mrqc_core::knowledge::{classify_drug, knowledge_status};
use mrqc_core::model::RecordCard;
use organ_core::json::{self, JsonValue};

const EXPECTED_DEFECT_IDS: [&str; 14] = [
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

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn fresh_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mrqc_dg_{}_{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&d);
    d
}
fn tree_hash(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, root, out);
                } else if p.is_file() {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.insert(rel, std::fs::read(&p).unwrap());
                }
            }
        }
    }
    walk(root, root, &mut out);
    out
}

#[test]
fn template_files_present() {
    assert_eq!(TEMPLATE_FILES.len(), 3);
    for (_, text) in TEMPLATE_FILES {
        assert!(json::parse(text).is_ok());
    }
    assert_eq!(knowledge_status().rules, 33);
    assert!(repo_root().join("data/templates").is_dir());
}

#[test]
fn det_rng_matches_cpython() {
    let mut a = DetRng::new(20261003);
    assert_eq!(a.random(), 0.028164495600748074);
    assert_eq!(a.random(), 0.9217604846129798);
    assert_eq!(a.random(), 0.33883843507066314);
    assert_eq!(a.random(), 0.1434055107959067);
    let mut b = DetRng::new(20261004);
    assert_eq!(b.random(), 0.17460787336641603);
    assert_eq!(b.random(), 0.7545720882920675);
    let mut c = DetRng::new(12345678);
    assert_eq!(c.random(), 0.7202671550185803);
}

#[test]
fn det_rng_deterministic() {
    let mut a = DetRng::new(20261003);
    let mut b = DetRng::new(20261003);
    for _ in 0..200 {
        assert_eq!(a.random(), b.random());
        assert_eq!(a.randint(1, 1000), b.randint(1, 1000));
        assert_eq!(
            a.choice("abcdefgh".as_bytes()),
            b.choice("abcdefgh".as_bytes())
        );
    }
    let pool: Vec<i32> = (0..20).collect();
    let mut pa = pool.clone();
    let mut pb = pool.clone();
    a.shuffle(&mut pa);
    b.shuffle(&mut pb);
    assert_eq!(pa, pb);
    assert_eq!(a.minute_slot() % 15, 0);
    assert!(a.chance(1.0));
    assert!(!a.chance(0.0));
    let picked = a.pick(&pool, 5);
    assert_eq!(picked.len(), 5);
}

#[test]
fn generate_clean_bit_reproducible() {
    let d1 = fresh_dir("clean_a");
    let d2 = fresh_dir("clean_b");
    generate_clean(&d1.to_string_lossy(), 9, 20261003).unwrap();
    generate_clean(&d2.to_string_lossy(), 9, 20261003).unwrap();
    let t1 = tree_hash(&d1);
    let t2 = tree_hash(&d2);
    assert_eq!(t1, t2);
    assert!(t1.len() > 9 * 5);
    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn generate_paired_bit_reproducible() {
    let d1 = fresh_dir("paired_a");
    let d2 = fresh_dir("paired_b");
    generate_paired(&d1.to_string_lossy(), 2, 6, 20261004).unwrap();
    generate_paired(&d2.to_string_lossy(), 2, 6, 20261004).unwrap();
    assert_eq!(tree_hash(&d1), tree_hash(&d2));
    let _ = std::fs::remove_dir_all(&d1);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn generated_datasets_pass_verification() {
    let base = fresh_dir("verify");
    let s = base.join("s");
    let p = base.join("p");
    generate_clean(&s.to_string_lossy(), 9, 123).unwrap();
    generate_paired(&p.to_string_lossy(), 2, 6, 456).unwrap();
    let rc = verify_dataset(&s.to_string_lossy()).unwrap();
    let rp = verify_dataset(&p.to_string_lossy()).unwrap();
    assert!(rc.problems.is_empty(), "{:?}", rc.problems);
    assert!(rp.problems.is_empty(), "{:?}", rp.problems);
    assert_eq!(rc.records, 9);
    assert_eq!(rp.records, 34);
    assert_eq!(rp.clean, 6);
    let keys: BTreeSet<&str> = rp.defect_counts.keys().map(|s| s.as_str()).collect();
    let want: BTreeSet<&str> = EXPECTED_DEFECT_IDS.iter().copied().collect();
    assert_eq!(keys, want);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn injection_registry_matches_id_table() {
    assert_eq!(INJECTION_ORDER.to_vec(), EXPECTED_DEFECT_IDS.to_vec());
    assert_eq!(INJECTIONS.len(), 14);
    for did in EXPECTED_DEFECT_IDS {
        let meta = INJECTIONS.iter().find(|m| m.defect_id == did).unwrap();
        assert!(meta.channel == "formal" || meta.channel == "integrity");
        assert!([
            "required_field",
            "timeliness",
            "cross_consistency",
            "medication_logic",
            "lab_logic",
            "signature_format",
            "timeline_logic"
        ]
        .contains(&meta.check_type));
        assert!(!meta.diseases.is_empty());
        assert!(meta
            .diseases
            .iter()
            .all(|d| ["cap", "appendicitis", "gallstone"].contains(d)));
    }
}

#[test]
fn defects_json_shape() {
    let p = fresh_dir("shape");
    generate_paired(&p.to_string_lossy(), 1, 2, 7).unwrap();
    let data =
        json::parse(&std::fs::read_to_string(p.join("defect_C-LAB-02_01/defects.json")).unwrap())
            .unwrap();
    assert_eq!(data.get("clean_pair").unwrap().as_bool(), Some(false));
    let d0 = data.get("defects").unwrap().get_idx(0).unwrap();
    assert_eq!(d0.get("defect_id").unwrap().as_str(), Some("C-LAB-02"));
    assert_eq!(d0.get("rule_id").unwrap().as_str(), Some("C-LAB-02"));
    assert_eq!(d0.get("expect_status").unwrap().as_str(), Some("fail"));
    let also: Vec<&str> = d0
        .get("also_expect")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    assert_eq!(also, vec!["C-LAB-01"]);
    let ctrl =
        json::parse(&std::fs::read_to_string(p.join("ctrl_cap_01/defects.json")).unwrap()).unwrap();
    assert_eq!(ctrl.get("clean_pair").unwrap().as_bool(), Some(true));
    assert!(ctrl.get("defects").unwrap().as_array().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn truth_card_matches_drug_dict() {
    let s = fresh_dir("drugs");
    generate_clean(&s.to_string_lossy(), 9, 20261003).unwrap();
    for e in std::fs::read_dir(&s).unwrap().flatten() {
        let tp = e.path().join("truth.json");
        let truth = json::parse(&std::fs::read_to_string(&tp).unwrap()).unwrap();
        let card = RecordCard::from_json(&truth).unwrap();
        for med in &card.medications {
            let name = match &med.drug_name.as_ref().unwrap().value {
                JsonValue::Str(s) => s.clone(),
                _ => String::new(),
            };
            let derived = classify_drug(&name);
            assert_eq!(
                med.is_antibiotic.as_ref().unwrap().value,
                JsonValue::Bool(derived.0)
            );
            let level = med
                .antibiotic_level
                .as_ref()
                .map(|f| match &f.value {
                    JsonValue::Str(s) => s.clone(),
                    _ => String::new(),
                })
                .unwrap_or_default();
            assert_eq!(level, derived.1);
        }
    }
    let _ = std::fs::remove_dir_all(&s);
}

#[test]
fn timeline_sorted_and_events_from_vocabulary() {
    let s = fresh_dir("timeline");
    generate_clean(&s.to_string_lossy(), 9, 20261003).unwrap();
    let vocab = [
        "入院",
        "术前讨论",
        "知情同意",
        "手术",
        "术后首次病程",
        "出院",
        "入院记录完成",
        "首次病程记录",
        "危急值处置",
        "用血审批",
    ];
    for e in std::fs::read_dir(&s).unwrap().flatten() {
        let tp = e.path().join("truth.json");
        let truth = json::parse(&std::fs::read_to_string(&tp).unwrap()).unwrap();
        let card = RecordCard::from_json(&truth).unwrap();
        let times: Vec<String> = card
            .timeline
            .iter()
            .filter_map(|ev| ev.time.as_ref())
            .filter_map(|t| match &t.value {
                JsonValue::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect();
        let mut sorted = times.clone();
        sorted.sort();
        assert_eq!(times, sorted);
        for ev in &card.timeline {
            assert!(vocab.contains(&ev.event.as_str()), "{}", ev.event);
        }
    }
    let _ = std::fs::remove_dir_all(&s);
}

#[test]
fn repo_datasets_dod() {
    let root = repo_root();
    let rs = verify_dataset(&root.join("data/samples").to_string_lossy()).unwrap();
    assert!(rs.problems.is_empty(), "{:?}", rs.problems);
    assert!(rs.records >= 60);
    let rp = verify_dataset(&root.join("data/paired").to_string_lossy()).unwrap();
    assert!(rp.problems.is_empty(), "{:?}", rp.problems);
    assert!(rp.clean >= 10);
    for did in EXPECTED_DEFECT_IDS {
        assert!(
            rp.defect_counts.get(did).copied().unwrap_or(0) >= 3,
            "{}",
            did
        );
    }
    // samples has no defects.json
    let mut any = false;
    for e in std::fs::read_dir(root.join("data/samples"))
        .unwrap()
        .flatten()
    {
        if e.path().join("defects.json").exists() {
            any = true;
        }
    }
    assert!(!any);
}

#[test]
fn regenerating_repo_datasets_is_byte_identical() {
    let root = repo_root();
    let s = fresh_dir("full_samples");
    let p = fresh_dir("full_paired");
    generate_clean(&s.to_string_lossy(), 60, 20261003).unwrap();
    generate_paired(&p.to_string_lossy(), 3, 12, 20261004).unwrap();
    let strip = |mut m: BTreeMap<String, Vec<u8>>| -> BTreeMap<String, Vec<u8>> {
        m.retain(|k, _| !k.ends_with(".gitkeep"));
        m
    };
    let repo_s = strip(tree_hash(&root.join("data/samples")));
    let repo_p = strip(tree_hash(&root.join("data/paired")));
    let gen_s = strip(tree_hash(&s));
    let gen_p = strip(tree_hash(&p));
    assert_eq!(repo_s.len(), gen_s.len());
    assert_eq!(repo_p.len(), gen_p.len());
    assert!(repo_s == gen_s, "samples regeneration differs");
    assert!(repo_p == gen_p, "paired regeneration differs");
    let _ = std::fs::remove_dir_all(&s);
    let _ = std::fs::remove_dir_all(&p);
}
