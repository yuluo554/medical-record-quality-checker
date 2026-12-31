//! CLI 测试（port of tests/test_cli.py + CLI 接线断言）。

use std::path::{Path, PathBuf};

use organ_core::json;

fn run(args: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let rc = mrqc_cli::run_main(&argv, &mut out, &mut err);
    (
        rc,
        String::from_utf8_lossy(&out).to_string(),
        String::from_utf8_lossy(&err).to_string(),
    )
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mrqc_cli_{}_{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let p = e.path();
        if p.is_file() {
            std::fs::copy(&p, dst.join(e.file_name())).unwrap();
        }
    }
}

#[test]
fn version_flag() {
    let (rc, out, _err) = run(&["--version"]);
    assert_eq!(rc, 0);
    assert!(out.contains("mrqc 0.2.0"), "{}", out);
}

#[test]
fn help_outputs_and_argparse_errors() {
    let (rc, out, _) = run(&["--help"]);
    assert_eq!(rc, 0);
    assert!(out.starts_with("usage: mrqc [-h] [--version] {demo,parse,check,run,benchmark} ..."));
    for sub in ["demo", "parse", "check", "run", "benchmark"] {
        let (rc, out, _) = run(&[sub, "-h"]);
        assert_eq!(rc, 0, "{}", sub);
        assert!(out.starts_with(&format!("usage: mrqc {}", sub)), "{}", out);
    }
    let (rc, out, err) = run(&[]);
    assert_eq!(rc, 2);
    assert!(out.is_empty());
    assert!(err.contains("the following arguments are required: command"));
    let (rc, _, err) = run(&["foo"]);
    assert_eq!(rc, 2);
    assert!(err.contains("invalid choice: 'foo'"));
    let (rc, _, err) = run(&["parse"]);
    assert_eq!(rc, 2);
    assert!(err.contains("the following arguments are required: --input"));
    let (rc, _, err) = run(&["parse", "--input"]);
    assert_eq!(rc, 2);
    assert!(err.contains("argument --input: expected one argument"));
    let (rc, _, err) = run(&["parse", "--input", "data/samples/cap_001", "extra"]);
    assert_eq!(rc, 2);
    assert!(err.contains("unrecognized arguments: extra"));
    let (rc, _, err) = run(&["benchmark", "foo"]);
    assert_eq!(rc, 2);
    assert!(err.contains("argument bench: invalid choice: 'foo'"));
    let (rc, _, err) = run(&["benchmark", "parse", "--min-f1", "abc"]);
    assert_eq!(rc, 2);
    assert!(err.contains("argument --min-f1: invalid float value: 'abc'"));
}

#[test]
fn demo_runs() {
    let (rc, out, err) = run(&["demo"]);
    assert_eq!(rc, 0, "stderr: {}", err);
    assert!(out.contains("病历参数卡"));
    assert!(out.contains("路线图"));
    assert!(out.contains("不是临床决策支持工具"));
    assert!(out.contains("已注册 6 个部件解析器"));
    assert!(out.contains("raw=0 份 / blocks=42 块 / rules=33 条"));
    assert!(out.contains("33 条规则 → 28 条结论"));
    assert!(out.contains("解析   ") && out.contains("质控   "));
}

#[test]
fn parse_missing_dir_reports_warning() {
    let tmp = tmp_dir("parse_missing");
    let missing = tmp.join("no_such_dir");
    let (rc, out, err) = run(&["parse", "--input", &missing.to_string_lossy()]);
    assert_eq!(rc, 0);
    assert!(out.contains("no_such_dir"));
    assert!(json::parse(&out).is_ok());
    assert!(err.contains("[提示] 1 条解析告警"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn check_with_unrelated_text_is_rc0() {
    let tmp = tmp_dir("check_unrelated");
    std::fs::write(tmp.join("record.txt"), "随便一段不属于任何部件的文本").unwrap();
    let (rc, out, err) = run(&["check", "--input", &tmp.to_string_lossy()]);
    assert_eq!(rc, 0, "stderr: {}", err);
    let arr = json::parse(&out).unwrap();
    assert!(arr.as_array().is_some());
    assert!(err.contains("[结论] 共 33 条规则参评"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn run_end_to_end_prints_conclusion_json() {
    let rec = repo_root().join("data/paired/defect_C-LAB-02_01");
    let (rc, out, err) = run(&["run", "--input", &rec.to_string_lossy()]);
    assert_eq!(rc, 0, "stderr: {}", err);
    let data = json::parse(&out).unwrap();
    assert_eq!(
        data.get("record_id").unwrap().as_str(),
        Some("defect_C-LAB-02_01")
    );
    let summary = data.get("summary").unwrap();
    assert_eq!(summary.get("overall").unwrap().as_str(), Some("fail"));
    assert_eq!(summary.get("n_rules").unwrap().as_i64(), Some(33));
    let findings = data.get("findings").unwrap().as_array().unwrap();
    assert!(findings
        .iter()
        .any(|f| f.get("status").unwrap().as_str() != Some("pass")));
    let timings = data.get("timings").unwrap().as_object().unwrap();
    let keys: Vec<&str> = timings.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, vec!["解析", "LLM兜底", "质控", "汇总", "导出"]);
    assert!(err.contains("[汇总] 总体结论：不通过 ｜ 参评规则 33 条"));
    assert!(err.contains("[耗时]"));
}

#[cfg(feature = "report")]
#[test]
fn run_report_exports_docx() {
    let tmp = tmp_dir("run_report");
    let out_docx = tmp.join("r.docx");
    let rec = repo_root().join("data/paired/defect_C-LAB-02_01");
    let (rc, _out, err) = run(&[
        "run",
        "--input",
        &rec.to_string_lossy(),
        "--report",
        &out_docx.to_string_lossy(),
    ]);
    assert_eq!(rc, 0, "stderr: {}", err);
    assert!(out_docx.is_file());
    assert!(err.contains("已导出 docx"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn run_missing_input_exit_1() {
    let tmp = tmp_dir("run_missing");
    let (rc, out, err) = run(&["run", "--input", &tmp.join("nope").to_string_lossy()]);
    assert_eq!(rc, 1);
    assert!(out.is_empty());
    assert!(err.contains("输入目录不存在"), "{}", err);
    assert!(err.contains("[错误] 流水线失败：FileNotFoundError: 输入目录不存在"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn benchmark_no_name_exit_2() {
    let (rc, out, err) = run(&["benchmark"]);
    assert_eq!(rc, 2);
    assert!(out.is_empty());
    assert!(err.contains("[未实现] 基准名可选 parse"));
}

#[test]
fn benchmark_parse_on_subset() {
    let tmp = tmp_dir("bench_subset");
    for name in ["cap_001", "appendicitis_001", "gallstone_001"] {
        copy_tree(
            &repo_root().join("data/samples").join(name),
            &tmp.join(name),
        );
    }
    let (rc, out, err) = run(&["benchmark", "parse", "--data", &tmp.to_string_lossy()]);
    assert_eq!(rc, 0, "stderr: {}", err);
    let r = json::parse(&out).unwrap();
    assert_eq!(r.get("n_records").unwrap().as_i64(), Some(3));
    assert_eq!(r.get("f1").unwrap().as_f64(), Some(1.0));
    assert_eq!(
        r.get("records_with_evidence_violations").unwrap().as_i64(),
        Some(0)
    );
    // gate failure
    let (rc, _out, err) = run(&[
        "benchmark",
        "parse",
        "--data",
        &tmp.to_string_lossy(),
        "--min-f1",
        "1.01",
    ]);
    assert_eq!(rc, 1);
    assert!(err.contains("[未达标] F1 1.0000 < 门槛 1.0100"), "{}", err);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn benchmark_parse_missing_dir_exit_2() {
    let tmp = tmp_dir("bench_missing");
    let (rc, _, err) = run(&[
        "benchmark",
        "parse",
        "--data",
        &tmp.join("nope").to_string_lossy(),
    ]);
    assert_eq!(rc, 2);
    assert!(err.contains("[错误] 数据集目录不存在"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn benchmark_detect_on_paired() {
    let paired = repo_root().join("data/paired");
    let (rc, out, err) = run(&["benchmark", "detect", "--data", &paired.to_string_lossy()]);
    assert_eq!(rc, 0, "stderr: {}", err);
    let r = json::parse(&out).unwrap();
    assert!(r.get("details").is_none());
    assert!(r.get("detection_rate").unwrap().as_f64().unwrap() >= 0.95);
    assert_eq!(r.get("clean_false_positives").unwrap().as_i64(), Some(0));
    assert_eq!(r.get("unexpected_findings").unwrap().as_i64(), Some(0));
    assert_eq!(r.get("n_non_pass_findings").unwrap().as_i64(), Some(45));
    assert_eq!(r.get("detection_rate").unwrap().as_f64(), Some(1.0));
    assert_eq!(r.get("basis_linkage_rate").unwrap().as_f64(), Some(1.0));
}

#[test]
fn benchmark_detect_gate_fails_on_impossible_threshold() {
    let paired = repo_root().join("data/paired");
    let (rc, _out, err) = run(&[
        "benchmark",
        "detect",
        "--data",
        &paired.to_string_lossy(),
        "--min-detection-rate",
        "1.1",
    ]);
    assert_eq!(rc, 1);
    assert!(err.contains("未达标"), "{}", err);
    assert!(err.contains("1.10"), "{}", err);
}

#[test]
fn benchmark_detect_missing_dir_exit_2() {
    let tmp = tmp_dir("bench_detect_missing");
    let (rc, _, err) = run(&[
        "benchmark",
        "detect",
        "--data",
        &tmp.join("nope").to_string_lossy(),
    ]);
    assert_eq!(rc, 2);
    assert!(err.contains("[错误] 数据集目录不存在"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn datagen_cli_small_and_verify() {
    let tmp = tmp_dir("datagen_cli");
    let clean = tmp.join("clean");
    let (rc, out, err) = run(&[
        "datagen",
        "--out",
        &clean.to_string_lossy(),
        "--count",
        "3",
        "--seed",
        "20261003",
    ]);
    assert_eq!(rc, 0, "stderr: {}", err);
    assert!(out.contains("干净集生成完成"));
    assert!(out.contains("共 3 份（seed=20261003）"));
    let (rc, out, err) = run(&["datagen", "--verify", &clean.to_string_lossy()]);
    assert_eq!(rc, 0, "stderr: {}", err);
    assert!(out.contains("记录 3 份（干净对照 0 份）"));
    assert!(out.contains("[通过]"));
    let paired = tmp.join("paired");
    let (rc, out, err) = run(&[
        "datagen",
        "--out",
        &paired.to_string_lossy(),
        "--paired",
        "--per-defect",
        "1",
        "--clean-controls",
        "2",
        "--seed",
        "7",
    ]);
    assert_eq!(rc, 0, "stderr: {}", err);
    assert!(out.contains("缺陷注入：14 类 × 1 份"));
    let (rc, out, _err) = run(&["datagen", "--verify", &paired.to_string_lossy()]);
    assert_eq!(rc, 0);
    assert!(out.contains("缺陷覆盖：C-ANTI-01×1"), "{}", out);
    assert!(out.contains("C-LAB-02×1"));
    // no args -> help + rc 2
    let (rc, out, _) = run(&["datagen"]);
    assert_eq!(rc, 2);
    assert!(out.contains("合成病历生成器"));
    let (rc, out, _) = run(&["datagen", "-h"]);
    assert_eq!(rc, 0);
    assert!(out.contains("--verify"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn web_hidden_command_without_feature() {
    if !cfg!(feature = "web") {
        let (rc, _out, err) = run(&["web"]);
        assert_eq!(rc, 2);
        assert!(err.contains("[缺依赖] Web 面板需要 web 组件"), "{}", err);
    }
    let (rc, out, _) = run(&["web", "-h"]);
    assert_eq!(rc, 0);
    assert!(out.contains("usage: mrqc web"));
}
