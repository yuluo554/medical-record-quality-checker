//! docx 报告导出测试（port of tests/test_report.py）：内容、0 外链、无时间戳/用户名、字节确定性。
#![cfg(feature = "report")]

use std::io::Read;
use std::path::{Path, PathBuf};

use mrqc_core::model::*;
use mrqc_core::pipeline::summarize;
use mrqc_core::report::export_report;
use mrqc_core::rules::{Basis, Finding, Severity};
use organ_core::json::JsonValue;

fn fv(v: &str) -> FieldValue {
    FieldValue::of(JsonValue::str(v))
}
fn card() -> RecordCard {
    RecordCard {
        patient: PatientInfo {
            name: Some(fv("张三（合成）")),
            department: Some(fv("普通外科")),
            age: Some(FieldValue {
                value: JsonValue::Int(45),
                unit: "岁".into(),
                confidence: 1.0,
                evidence: vec![],
            }),
            ..Default::default()
        },
        ..Default::default()
    }
}
fn mk_finding(
    rule_id: &str,
    status: &str,
    severity: Severity,
    basis: bool,
    suggestion: &str,
) -> Finding {
    Finding {
        rule_id: rule_id.to_string(),
        rule_name: "测试规则（出院记录未签名）".to_string(),
        severity,
        basis: if basis {
            Some(Basis {
                document: "病历书写基本规范".into(),
                document_no: "卫医政发〔2010〕11号".into(),
                clause: "第三条".into(),
                quote: "病历书写应当客观、真实、准确。".into(),
                status: "已核对".into(),
            })
        } else {
            None
        },
        evidence: vec![Evidence::new("出院记录", "患者生命体征平稳，予以出院。")],
        suggestion: suggestion.to_string(),
        status: status.to_string(),
    }
}
fn docx_entries(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut out = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        out.push((f.name().to_string(), buf));
    }
    out
}
fn docx_text(path: &Path) -> String {
    let entries = docx_entries(path);
    let (_, xml) = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .expect("document.xml");
    let xml = String::from_utf8(xml.clone()).unwrap();
    // concatenate all <w:t ...>text</w:t>
    let mut out = String::new();
    let mut rest = xml.as_str();
    while let Some(start) = rest.find("<w:t") {
        let after = &rest[start..];
        let open_end = after.find('>').unwrap();
        let content_start = &after[open_end + 1..];
        let close = content_start.find("</w:t>").unwrap();
        out.push_str(&content_start[..close]);
        out.push('\n');
        rest = &content_start[close + 6..];
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}
fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mrqc_report_tests_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn export_report_minimal_record() {
    let out = tmp("minimal.docx");
    let _ = std::fs::remove_file(&out);
    export_report(
        &card(),
        &[],
        &out.to_string_lossy(),
        Some(&summarize(&[], Some(33))),
    )
    .unwrap();
    assert!(out.is_file() && std::fs::metadata(&out).unwrap().len() > 0);
    let texts = docx_text(&out);
    assert!(texts.contains("病历内涵质控报告"));
    assert!(texts.contains("不是临床决策支持工具"));
    assert!(texts.contains("全部规则通过"));
    assert!(texts.contains("质控医师（签字）") && texts.contains("复核医师（签字）"));
    let _ = std::fs::remove_file(&out);
}

#[test]
fn export_report_findings_with_basis() {
    let findings = vec![
        mk_finding("F-SIGN-01", "fail", Severity::High, true, "请补签名"),
        mk_finding("F-TIME-03", "need_confirm", Severity::NeedConfirm, true, ""),
    ];
    let out = tmp("nested/sub/r.docx");
    let _ = std::fs::remove_dir_all(out.parent().unwrap());
    export_report(
        &card(),
        &findings,
        &out.to_string_lossy(),
        Some(&summarize(&findings, Some(33))),
    )
    .unwrap();
    let texts = docx_text(&out);
    for expect in [
        "F-SIGN-01",
        "F-TIME-03",
        "卫医政发〔2010〕11号",
        "第三条",
        "病历书写应当客观、真实、准确",
        "[出院记录]",
        "较大风险",
        "待人工确认",
        "请补签名",
        "张三（合成）",
    ] {
        assert!(texts.contains(expect), "报告缺少内容：{}", expect);
    }
    let _ = std::fs::remove_file(&out);
}

#[test]
fn export_report_zero_external_links_and_no_timestamps() {
    let path = tmp("zero_links.docx");
    export_report(
        &card(),
        &[mk_finding(
            "F-SIGN-01",
            "fail",
            Severity::High,
            true,
            "请补签名",
        )],
        &path.to_string_lossy(),
        Some(&summarize(
            &[mk_finding(
                "F-SIGN-01",
                "fail",
                Severity::High,
                true,
                "请补签名",
            )],
            Some(33),
        )),
    )
    .unwrap();
    let entries = docx_entries(&path);
    for (name, data) in &entries {
        if name.ends_with(".rels") {
            let text = String::from_utf8_lossy(data);
            assert!(
                !text.contains("TargetMode=\"External\""),
                "docx 含外链关系：{}",
                name
            );
        }
        assert!(
            !name.contains("core.xml") && !name.contains("app.xml"),
            "unexpected metadata part: {}",
            name
        );
    }
    let xml = entries
        .iter()
        .find(|(n, _)| n == "word/document.xml")
        .map(|(_, d)| String::from_utf8_lossy(d).to_string())
        .unwrap();
    assert!(!xml.contains("w:rsid") && !xml.contains("<dc:creator") && !xml.contains("created"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn export_report_deterministic_bytes() {
    let p1 = tmp("det1.docx");
    let p2 = tmp("det2.docx");
    let findings = vec![mk_finding(
        "F-SIGN-01",
        "fail",
        Severity::High,
        true,
        "请补签名",
    )];
    let s = summarize(&findings, Some(33));
    export_report(&card(), &findings, &p1.to_string_lossy(), Some(&s)).unwrap();
    export_report(&card(), &findings, &p2.to_string_lossy(), Some(&s)).unwrap();
    let b1 = std::fs::read(&p1).unwrap();
    let b2 = std::fs::read(&p2).unwrap();
    assert_eq!(b1, b2);
    assert!(!b1.is_empty());
    let _ = std::fs::remove_file(&p1);
    let _ = std::fs::remove_file(&p2);
}

#[test]
fn export_report_summary_default_computed() {
    let out = tmp("summary_default.docx");
    export_report(&card(), &[], &out.to_string_lossy(), None).unwrap();
    let texts = docx_text(&out);
    assert!(texts.contains("参评规则"));
    assert!(texts.contains("— 条"));
    let _ = std::fs::remove_file(&out);
}
