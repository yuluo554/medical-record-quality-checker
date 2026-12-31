//! 报告导出层（docx，feature `report`）：签署栏/免责声明/分级统计/依据关联，
//! 0 外链、无时间戳、无用户名、两次导出字节一致。

use organ_core::exit::OrganError;
use organ_core::json::JsonValue;
use organ_core::num::py_format_fixed;

use crate::model::{FieldValue, RecordCard};
use crate::pipeline::{status_label, summarize};
use crate::rules::Finding;
use crate::util::{char_len, jf64_or, prefix_chars, pystr};

pub const DISCLAIMER: &str =
    "免责声明：本报告由病历内涵质控智能审核系统自动生成，只做病历书写质量与\
记录一致性质控，不是临床决策支持工具；评测与演示数据全部为合成数据，\
结论需经质控医师人工复核签字后方可使用，不构成诊疗依据。";

pub fn docx_available() -> bool {
    cfg!(feature = "report")
}

fn fv_text(fv: &Option<FieldValue>) -> String {
    let f = match fv {
        Some(f) => f,
        None => return "—".to_string(),
    };
    let text = match &f.value {
        JsonValue::Null => return "—".to_string(),
        JsonValue::Str(s) if s.is_empty() => return "—".to_string(),
        other => pystr(other),
    };
    if !f.unit.is_empty() && !text.ends_with(&f.unit) {
        format!("{}{}", text, f.unit)
    } else {
        text
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids most control chars; drop them defensively.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

struct Run {
    text: String,
    bold: bool,
    italic: bool,
    size: Option<u32>, // half-points
}

fn run(text: &str, bold: bool, italic: bool, size: Option<u32>) -> Run {
    Run {
        text: text.to_string(),
        bold,
        italic,
        size,
    }
}

fn run_xml(r: &Run) -> String {
    let mut rpr = String::new();
    if r.bold {
        rpr.push_str("<w:b/>");
    }
    if r.italic {
        rpr.push_str("<w:i/>");
    }
    if let Some(sz) = r.size {
        rpr.push_str(&format!(
            "<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>",
            sz, sz
        ));
    }
    let rpr = if rpr.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{}</w:rPr>", rpr)
    };
    format!(
        "<w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
        rpr,
        xml_escape(&r.text)
    )
}

fn paragraph_xml(style: Option<&str>, indent_twips: Option<i32>, runs: &[Run]) -> String {
    let mut ppr = String::new();
    if let Some(s) = style {
        ppr.push_str(&format!("<w:pStyle w:val=\"{}\"/>", s));
    }
    if let Some(ind) = indent_twips {
        ppr.push_str(&format!("<w:ind w:left=\"{}\"/>", ind));
    }
    let ppr = if ppr.is_empty() {
        String::new()
    } else {
        format!("<w:pPr>{}</w:pPr>", ppr)
    };
    let body: String = runs.iter().map(run_xml).collect();
    format!("<w:p>{}{}</w:p>", ppr, body)
}

fn table_xml(rows: &[(String, String)]) -> String {
    let mut out = String::new();
    out.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr>");
    out.push_str("<w:tblGrid><w:gridCol w:w=\"2600\"/><w:gridCol w:w=\"6000\"/></w:tblGrid>");
    for (left, right) in rows {
        out.push_str("<w:tr>");
        for (w, text) in [(2600, left), (6000, right)] {
            out.push_str(&format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr>",
                w
            ));
            out.push_str(&paragraph_xml(None, None, &[run(text, false, false, None)]));
            out.push_str("</w:tc>");
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

const CONTENT_TYPES: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
    "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
    "<Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>",
    "<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>",
    "</Types>"
);

const ROOT_RELS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>",
    "</Relationships>"
);

const DOCUMENT_RELS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
    "</Relationships>"
);

const STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/>",
    "<w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:eastAsia=\"宋体\"/><w:sz w:val=\"21\"/><w:szCs w:val=\"21\"/></w:rPr></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"Title\"><w:name w:val=\"Title\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:rPr><w:b/><w:sz w:val=\"36\"/><w:szCs w:val=\"36\"/></w:rPr></w:style>",
    "<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:rPr><w:b/><w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/></w:rPr></w:style>",
    "<w:style w:type=\"table\" w:styleId=\"TableGrid\"><w:name w:val=\"Table Grid\"/><w:tblPr><w:tblBorders>",
    "<w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>",
    "<w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>",
    "<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>",
    "<w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>",
    "<w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>",
    "<w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>",
    "</w:tblBorders></w:tblPr></w:style>",
    "</w:styles>"
);

fn build_document_xml(card: &RecordCard, findings: &[Finding], summary: &JsonValue) -> String {
    let mut body = String::new();
    // Title + disclaimer
    body.push_str(&paragraph_xml(
        Some("Title"),
        None,
        &[run("病历内涵质控报告", false, false, None)],
    ));
    body.push_str(&paragraph_xml(
        None,
        None,
        &[run(DISCLAIMER, true, false, Some(18))],
    ));

    // 一、患者基本信息
    body.push_str(&paragraph_xml(
        Some("Heading1"),
        None,
        &[run("一、患者基本信息", false, false, None)],
    ));
    let p = &card.patient;
    let basic_rows = vec![
        ("姓名".to_string(), fv_text(&p.name)),
        ("性别".to_string(), fv_text(&p.gender)),
        ("年龄".to_string(), fv_text(&p.age)),
        ("科室".to_string(), fv_text(&p.department)),
        ("床号".to_string(), fv_text(&p.bed)),
        ("入院时间".to_string(), fv_text(&p.admission_date)),
        ("出院时间".to_string(), fv_text(&p.discharge_date)),
        ("住院天数".to_string(), fv_text(&p.hospital_days)),
    ];
    body.push_str(&table_xml(&basic_rows));

    // 二、质控汇总
    body.push_str(&paragraph_xml(
        Some("Heading1"),
        None,
        &[run("二、质控汇总", false, false, None)],
    ));
    let sev_text = match summary.get("non_pass_severity") {
        Some(JsonValue::Object(pairs)) if !pairs.is_empty() => pairs
            .iter()
            .map(|(k, v)| format!("{} {} 条", k, pystr(v)))
            .collect::<Vec<_>>()
            .join("；"),
        _ => "无".to_string(),
    };
    let n_rules_text = match summary.get("n_rules") {
        Some(JsonValue::Null) | None => "—".to_string(),
        Some(v) => pystr(v),
    };
    let stat_rows = vec![
        ("参评规则".to_string(), format!("{} 条", n_rules_text)),
        (
            "结论总数".to_string(),
            format!(
                "{} 条（通过 {} / 不通过 {} / 待人工确认 {}）",
                pystr(summary.get("n_findings").unwrap_or(&JsonValue::Null)),
                pystr(summary.get("n_pass").unwrap_or(&JsonValue::Null)),
                pystr(summary.get("n_fail").unwrap_or(&JsonValue::Null)),
                pystr(summary.get("n_need_confirm").unwrap_or(&JsonValue::Null))
            ),
        ),
        (
            "总体结论".to_string(),
            match summary.get("overall_label") {
                Some(v) if v.truthy() => pystr(v),
                _ => "—".to_string(),
            },
        ),
        ("非 pass 结论分级分布".to_string(), sev_text),
        (
            "依据关联率".to_string(),
            format!(
                "{}%",
                py_format_fixed(jf64_or(summary.get("basis_linkage_rate"), 0.0) * 100.0, 1)
            ),
        ),
        (
            "解析告警".to_string(),
            format!("{} 条", card.parse_warnings.len()),
        ),
    ];
    body.push_str(&table_xml(&stat_rows));

    // 三、结论清单（非通过项）
    body.push_str(&paragraph_xml(
        Some("Heading1"),
        None,
        &[run("三、结论清单（非通过项）", false, false, None)],
    ));
    let non_pass: Vec<&Finding> = findings.iter().filter(|f| f.status != "pass").collect();
    if non_pass.is_empty() {
        body.push_str(&paragraph_xml(
            None,
            None,
            &[run("全部规则通过，无非通过结论。", false, false, None)],
        ));
    }
    for (idx, f) in non_pass.iter().enumerate() {
        let head = format!("{}. {} {}", idx + 1, f.rule_id, f.rule_name);
        let tag = format!("　［{}｜{}］", f.severity.label(), status_label(&f.status));
        body.push_str(&paragraph_xml(
            None,
            None,
            &[run(&head, true, false, None), run(&tag, false, false, None)],
        ));
        // basis line
        let mut runs: Vec<Run> = Vec::new();
        match &f.basis {
            None => runs.push(run("依据：未关联", false, true, None)),
            Some(b) => {
                runs.push(run(
                    &format!(
                        "依据：{} {} {}（{}）",
                        b.document, b.document_no, b.clause, b.status
                    ),
                    false,
                    false,
                    None,
                ));
                if !b.quote.is_empty() {
                    let mut quote = b.quote.replace('\n', " ");
                    if char_len(&quote) > 100 {
                        quote = format!("{}…", prefix_chars(&quote, 100));
                    }
                    runs.push(run("｜条文摘录：", true, false, None));
                    runs.push(run(&format!("「{}」", quote), false, false, None));
                }
            }
        }
        body.push_str(&paragraph_xml(None, Some(360), &runs));
        for ev in &f.evidence {
            body.push_str(&paragraph_xml(
                None,
                Some(360),
                &[
                    run("病历证据：", true, false, None),
                    run(&format!("[{}] {}", ev.part, ev.quote), false, false, None),
                ],
            ));
        }
        if !f.suggestion.is_empty() {
            body.push_str(&paragraph_xml(
                None,
                Some(360),
                &[
                    run("整改建议：", true, false, None),
                    run(&f.suggestion, false, false, None),
                ],
            ));
        }
    }

    // 四、通过项一览
    body.push_str(&paragraph_xml(
        Some("Heading1"),
        None,
        &[run("四、通过项一览", false, false, None)],
    ));
    let mut pass_rows: Vec<(String, String)> =
        vec![("规则 ID".to_string(), "规则名称".to_string())];
    for f in findings.iter().filter(|f| f.status == "pass") {
        pass_rows.push((f.rule_id.clone(), f.rule_name.clone()));
    }
    body.push_str(&table_xml(&pass_rows));

    // 五、签署栏
    body.push_str(&paragraph_xml(
        Some("Heading1"),
        None,
        &[run("五、签署栏", false, false, None)],
    ));
    body.push_str(&paragraph_xml(
        None,
        None,
        &[run(
            "自动质控：mrqc 病历内涵质控智能审核系统（规则引擎，数值结论全部来自确定性规则）。",
            false,
            false,
            None,
        )],
    ));
    body.push_str(&paragraph_xml(
        None,
        None,
        &[run(
            "质控医师（签字）：＿＿＿＿＿＿＿＿＿＿　　日期：＿＿＿＿年＿＿月＿＿日",
            false,
            false,
            None,
        )],
    ));
    body.push_str(&paragraph_xml(
        None,
        None,
        &[run(
            "复核医师（签字）：＿＿＿＿＿＿＿＿＿＿　　日期：＿＿＿＿年＿＿月＿＿日",
            false,
            false,
            None,
        )],
    ));
    body.push_str(&paragraph_xml(
        None,
        None,
        &[run(
            "说明：本报告为自动质控结果，须由质控医师复核签字后归档；「待人工确认」结论为规则无法硬判、需人工核对原文的事项。",
            false,
            false,
            Some(18),
        )],
    ));

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{}</w:body></w:document>",
        body
    )
}

#[cfg(feature = "report")]
fn write_docx_files(out_path: &str, files: &[(&str, &str)]) -> Result<(), OrganError> {
    use std::io::Write;
    let path = std::path::Path::new(out_path);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && parent != std::path::Path::new(".") {
            std::fs::create_dir_all(parent)
                .map_err(|e| organ_core::io::py_os_error(&parent.to_string_lossy(), &e))?;
        }
    }
    let mut buf: Vec<u8> = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        for (name, content) in files {
            zw.start_file(*name, opts)
                .map_err(|e| OrganError::os_error(format!("zip error: {}", e)))?;
            zw.write_all(content.as_bytes())
                .map_err(|e| OrganError::os_error(format!("zip write error: {}", e)))?;
        }
        zw.finish()
            .map_err(|e| OrganError::os_error(format!("zip finish error: {}", e)))?;
    }
    std::fs::write(path, &buf).map_err(|e| organ_core::io::py_os_error(out_path, &e))?;
    Ok(())
}

/// 导出 docx 质控报告。无 report feature 时返回 ImportError 形状的错误。
pub fn export_report(
    card: &RecordCard,
    findings: &[Finding],
    out_path: &str,
    summary: Option<&JsonValue>,
) -> Result<(), OrganError> {
    #[cfg(not(feature = "report"))]
    {
        let _ = (card, findings, out_path, summary);
        return Err(OrganError::new(
            1,
            "ImportError",
            "质控报告导出需要 report 组件：请重新构建启用 --features report",
        ));
    }
    #[cfg(feature = "report")]
    {
        let computed;
        let summary_ref: &JsonValue = match summary {
            Some(s) => s,
            None => {
                computed = summarize(findings, None);
                &computed
            }
        };
        let document_xml = build_document_xml(card, findings, summary_ref);
        let files: Vec<(&str, &str)> = vec![
            ("[Content_Types].xml", CONTENT_TYPES),
            ("_rels/.rels", ROOT_RELS),
            ("word/document.xml", document_xml.as_str()),
            ("word/styles.xml", STYLES_XML),
            ("word/_rels/document.xml.rels", DOCUMENT_RELS),
        ];
        write_docx_files(out_path, &files)
    }
}

pub fn export_from_pipeline(
    card: &RecordCard,
    findings: &[Finding],
    out_path: &str,
    summary: Option<&JsonValue>,
) -> Result<(), OrganError> {
    export_report(card, findings, out_path, summary)
}
