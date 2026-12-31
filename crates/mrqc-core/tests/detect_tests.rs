//! 配对集端到端检出回归（port of tests/test_detect_paired.py）。

use std::path::{Path, PathBuf};

use mrqc_core::eval::evaluate_detect;
use organ_core::json::JsonValue;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn results() -> JsonValue {
    evaluate_detect(&repo_root().join("data/paired").to_string_lossy()).unwrap()
}

#[test]
fn clean_controls_zero_false_positives() {
    let r = results();
    assert_eq!(r.get("n_clean_records").unwrap().as_i64(), Some(12));
    assert_eq!(r.get("clean_false_positives").unwrap().as_i64(), Some(0));
    assert!(r
        .get("clean_fp_detail")
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn all_defect_ids_fully_detected() {
    let r = results();
    assert_eq!(r.get("n_records").unwrap().as_i64(), Some(54));
    assert!(r
        .get("missed_detail")
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(r.get("unexpected_findings").unwrap().as_i64(), Some(0));
    assert_eq!(r.get("detection_rate").unwrap().as_f64(), Some(1.0));
    let per = r.get("per_defect_detection").unwrap().as_object().unwrap();
    assert_eq!(per.len(), 14);
    for (_, v) in per {
        let a = v.as_array().unwrap();
        assert_eq!(a[0].as_i64(), Some(3));
        assert_eq!(a[1].as_i64(), Some(3));
    }
}

#[test]
fn basis_linkage_complete() {
    let r = results();
    assert_eq!(r.get("basis_linkage_rate").unwrap().as_f64(), Some(1.0));
    assert_eq!(r.get("n_non_pass_findings").unwrap().as_i64(), Some(45));
}

#[test]
fn unverified_timeliness_detected_as_need_confirm() {
    let r = results();
    let details = r.get("details").unwrap().as_array().unwrap();
    let mut n = 0;
    for d in details {
        let main: Vec<&str> = d
            .get("expected_main")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        if main == vec!["F-TIME-03"] {
            n += 1;
            let non_pass = d.get("detected_non_pass").unwrap().as_array().unwrap();
            assert_eq!(non_pass.len(), 1);
            assert_eq!(
                non_pass[0].get("status").unwrap().as_str(),
                Some("need_confirm")
            );
        }
    }
    assert_eq!(n, 3);
}

#[test]
fn strip_details_removes_details_key() {
    let r = results();
    let s = mrqc_core::eval::strip_details(&r);
    assert!(s.get("details").is_none());
    let keys: Vec<&str> = s
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys[0], "n_records");
    assert_eq!(*keys.last().unwrap(), "n_non_pass_findings");
}
