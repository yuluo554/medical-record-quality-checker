//! Web 面板共享逻辑测试（port of tests/test_web.py 静态/路由行为部分，不需要 feature web）。

use std::path::{Path, PathBuf};

use mrqc_core::web_logic::*;
use organ_core::json::JsonValue;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn page_html_has_zero_external_links() {
    let html = page_html();
    assert!(!html.contains("http://") && !html.contains("https://"));
    for banned in ["<link", "script src", "@import", "url("] {
        assert!(!html.contains(banned), "页面禁止外链引用：{}", banned);
    }
    assert!(html.contains("不是临床决策支持工具"));
    assert!(html.contains("病历内涵质控"));
}

#[test]
fn page_html_inline_style_and_script() {
    let html = page_html();
    assert!(html.contains("<style>") && html.contains("<script>"));
    assert!(!html.contains("__TITLE__") && !html.contains("__DISCLAIMER__"));
}

#[test]
fn status_route_shape() {
    let data = status_json();
    assert_eq!(data.get("version").unwrap().as_str(), Some(VERSION));
    let n_rules = data.get("n_rules").unwrap().as_i64().unwrap();
    assert!(n_rules == 33);
    assert!(matches!(
        data.get("llm_available"),
        Some(JsonValue::Bool(_))
    ));
    assert!(data
        .get("disclaimer")
        .unwrap()
        .as_str()
        .unwrap()
        .contains("不是临床决策支持工具"));
}

#[test]
fn check_handler_with_uploaded_parts() {
    let rec = repo_root().join("data/paired/defect_C-LAB-02_01");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(&rec)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    names.sort();
    for p in names {
        if p.extension().and_then(|x| x.to_str()) == Some("txt") {
            files.push((
                p.file_name().unwrap().to_string_lossy().to_string(),
                std::fs::read(&p).unwrap(),
            ));
        }
    }
    let data = handle_check_files(&files).unwrap();
    let summary = data.get("summary").unwrap();
    assert_eq!(summary.get("overall").unwrap().as_str(), Some("fail"));
    assert_eq!(summary.get("n_rules").unwrap().as_i64(), Some(33));
    let findings = data.get("findings").unwrap().as_array().unwrap();
    let non_pass: Vec<&JsonValue> = findings
        .iter()
        .filter(|f| f.get("status").unwrap().as_str() != Some("pass"))
        .collect();
    assert!(!non_pass.is_empty());
    assert!(non_pass
        .iter()
        .all(|f| !matches!(f.get("basis"), None | Some(JsonValue::Null))));
    assert!(data
        .get("disclaimer")
        .unwrap()
        .as_str()
        .unwrap()
        .contains("不是临床决策支持工具"));
    let timings = data.get("timings").unwrap().as_object().unwrap();
    let keys: Vec<&str> = timings.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["解析", "LLM兜底", "质控", "汇总", "导出"]);
    assert!(data
        .get("record_id")
        .unwrap()
        .as_str()
        .unwrap()
        .starts_with("web_"));
}
