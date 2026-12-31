//! 编排层与流水线节点测试（port of tests/test_pipeline.py + tests/test_pipeline_stages.py）。

use std::path::{Path, PathBuf};

use mrqc_core::pipeline::*;
use mrqc_core::rules::{Basis, Finding, Severity};
use organ_core::json::{self, JsonValue};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn record() -> String {
    repo_root()
        .join("data/paired/defect_C-LAB-02_01")
        .to_string_lossy()
        .to_string()
}
fn mk_finding(rule_id: &str, status: &str, severity: Severity, with_basis: bool) -> Finding {
    Finding {
        rule_id: rule_id.to_string(),
        rule_name: "测试规则".to_string(),
        severity,
        basis: if with_basis {
            Some(Basis {
                document: "规范".into(),
                document_no: "文号".into(),
                clause: "第一条".into(),
                quote: "引文".into(),
                status: "已核对".into(),
            })
        } else {
            None
        },
        evidence: vec![],
        suggestion: String::new(),
        status: status.to_string(),
    }
}

#[test]
fn nodes_run_in_order_with_timing() {
    let mut pipe = Pipeline::new("mrqc");
    let order: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>> = Default::default();
    let o = order.clone();
    pipe.add_node(
        "a",
        Box::new(move |_ctx| {
            o.borrow_mut().push("a");
            Ok(())
        }),
    )
    .unwrap();
    let o = order.clone();
    pipe.add_node(
        "b",
        Box::new(move |_ctx| {
            o.borrow_mut().push("b");
            Ok(())
        }),
    )
    .unwrap();
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    assert_eq!(*order.borrow(), vec!["a", "b"]);
    assert_eq!(pipe.success, Some(true));
    let keys: Vec<&str> = ctx.timings.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["a", "b"]);
    assert!(pipe.results.iter().all(|r| r.seconds >= 0.0));
}

#[test]
fn failure_stops_pipeline_and_keeps_results() {
    let mut pipe = Pipeline::new("mrqc");
    let ran: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>> = Default::default();
    let r = ran.clone();
    pipe.add_node(
        "ok",
        Box::new(move |_ctx| {
            r.borrow_mut().push("ok");
            Ok(())
        }),
    )
    .unwrap();
    pipe.add_node(
        "bad",
        Box::new(|_ctx| {
            Err(organ_core::exit::OrganError::new(
                1,
                "RuntimeError",
                "解析失败示例",
            ))
        }),
    )
    .unwrap();
    let r = ran.clone();
    pipe.add_node(
        "never",
        Box::new(move |_ctx| {
            r.borrow_mut().push("never");
            Ok(())
        }),
    )
    .unwrap();
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    assert_eq!(*ran.borrow(), vec!["ok"]);
    assert_eq!(pipe.success, Some(false));
    assert_eq!(pipe.results.len(), 2);
    assert!(pipe.results[0].ok);
    assert!(!pipe.results[1].ok);
    assert!(pipe.results[1].error.contains("解析失败示例"));
}

#[test]
fn duplicate_node_rejected() {
    let mut pipe = Pipeline::new("mrqc");
    pipe.add_node("x", Box::new(|_ctx| Ok(()))).unwrap();
    let err = pipe.add_node("x", Box::new(|_ctx| Ok(()))).unwrap_err();
    assert!(err.message.contains("重复"), "{}", err.message);
}

#[test]
fn summarize_all_pass() {
    let findings = vec![
        mk_finding("F-X", "pass", Severity::High, true),
        mk_finding("F-Y", "pass", Severity::High, true),
    ];
    let s = summarize(&findings, Some(33));
    assert_eq!(s.get("overall").unwrap().as_str(), Some("pass"));
    assert_eq!(s.get("overall_label").unwrap().as_str(), Some("通过"));
    assert_eq!(s.get("n_pass").unwrap().as_i64(), Some(2));
    assert_eq!(s.get("n_fail").unwrap().as_i64(), Some(0));
    assert_eq!(s.get("n_need_confirm").unwrap().as_i64(), Some(0));
    assert_eq!(s.get("basis_linkage_rate").unwrap().as_f64(), Some(1.0));
    assert!(s
        .get("non_pass_severity")
        .unwrap()
        .as_object()
        .unwrap()
        .is_empty());
}

#[test]
fn summarize_fail_overrides_need_confirm() {
    let findings = vec![
        mk_finding("F-X", "pass", Severity::High, true),
        mk_finding("F-C", "need_confirm", Severity::NeedConfirm, false),
        mk_finding("F-B", "fail", Severity::Critical, true),
    ];
    let s = summarize(&findings, Some(33));
    assert_eq!(s.get("overall").unwrap().as_str(), Some("fail"));
    assert_eq!(s.get("n_fail").unwrap().as_i64(), Some(1));
    assert_eq!(s.get("n_need_confirm").unwrap().as_i64(), Some(1));
    let sev: Vec<&str> = s
        .get("non_pass_severity")
        .unwrap()
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(sev, vec!["CRITICAL", "NEED_CONFIRM"]);
    assert_eq!(s.get("basis_linkage_rate").unwrap().as_f64(), Some(0.5));
}

#[test]
fn summarize_only_need_confirm_is_manual_review() {
    let s = summarize(
        &[mk_finding(
            "F-C",
            "need_confirm",
            Severity::NeedConfirm,
            true,
        )],
        Some(33),
    );
    assert_eq!(s.get("overall").unwrap().as_str(), Some("need_confirm"));
    assert_eq!(s.get("overall_label").unwrap().as_str(), Some("需人工复核"));
    let s2 = summarize(&[], None);
    assert!(matches!(s2.get("n_rules"), Some(JsonValue::Null)));
}

#[test]
fn build_pipeline_end_to_end_on_real_record() {
    let mut pipe = build_pipeline(&record(), "", true).unwrap();
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    assert_eq!(pipe.success, Some(true));
    let keys: Vec<&str> = ctx.timings.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["解析", "LLM兜底", "质控", "汇总", "导出"]);
    assert_eq!(ctx.n_rules, Some(33));
    let s = ctx.summary.as_ref().unwrap();
    assert_eq!(s.get("n_rules").unwrap().as_i64(), Some(33));
    assert_eq!(s.get("overall").unwrap().as_str(), Some("fail"));
    let non_pass = ctx.findings.iter().filter(|f| f.status != "pass").count();
    assert!(non_pass > 0);
    let n_fail = ctx.findings.iter().filter(|f| f.status == "fail").count();
    let n_need = ctx
        .findings
        .iter()
        .filter(|f| f.status == "need_confirm")
        .count();
    assert_eq!(n_fail + n_need, non_pass);
    let json_text =
        JsonValue::Array(ctx.findings.iter().map(|f| f.to_json()).collect()).to_python();
    assert!(json::parse(&json_text).is_ok());
}

#[test]
fn build_pipeline_missing_input_fails_pipeline() {
    let missing = repo_root().join("data/no_such_dir");
    let mut pipe = build_pipeline(&missing.to_string_lossy(), "", true).unwrap();
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    assert_eq!(pipe.success, Some(false));
    assert!(pipe
        .results
        .iter()
        .any(|r| !r.ok && r.error.contains("输入目录不存在")));
    let names: Vec<&str> = pipe.results.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["解析"]);
}

#[test]
fn build_pipeline_without_llm_node() {
    let mut pipe = build_pipeline(&record(), "", false).unwrap();
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    assert_eq!(pipe.success, Some(true));
    let keys: Vec<&str> = ctx.timings.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["解析", "质控", "汇总", "导出"]);
}

#[cfg(feature = "report")]
#[test]
fn build_pipeline_export_node_writes_docx() {
    let out =
        std::env::temp_dir().join(format!("mrqc_pipeline_report_{}.docx", std::process::id()));
    let _ = std::fs::remove_file(&out);
    let mut pipe = build_pipeline(&record(), &out.to_string_lossy(), true).unwrap();
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    assert_eq!(pipe.success, Some(true));
    assert!(out.is_file());
    let _ = std::fs::remove_file(&out);
}
