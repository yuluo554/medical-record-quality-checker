//! Web 面板共享逻辑（内联单页 0 外链 + /api/status + /api/check 处理），与 feature `web` 解耦便于测试。

use std::sync::atomic::{AtomicU64, Ordering};

use organ_core::json::JsonValue;

use crate::knowledge::knowledge_status;
use crate::llm::llm_available;
use crate::pipeline::{build_pipeline, Ctx};

pub const PAGE_TITLE: &str = "mrqc 病历内涵质控";
pub const DISCLAIMER: &str = "本系统只做病历书写质量与记录一致性质控，不是临床决策支持工具；演示数据全部为合成数据，不构成诊疗依据。";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const PAGE_TEMPLATE: &str = include_str!("../assets/page.html");

/// 免构建内联单页（占位符已替换；无任何外链）。
pub fn page_html() -> String {
    PAGE_TEMPLATE
        .replace("__TITLE__", PAGE_TITLE)
        .replace("__DISCLAIMER__", DISCLAIMER)
}

pub fn web_available() -> bool {
    cfg!(feature = "web")
}

pub fn status_json() -> JsonValue {
    let ks = knowledge_status();
    JsonValue::obj(vec![
        ("version", JsonValue::str(VERSION)),
        ("n_rules", JsonValue::Int(ks.rules as i64)),
        ("n_blocks", JsonValue::Int(ks.blocks as i64)),
        ("llm_available", JsonValue::Bool(llm_available())),
        ("disclaimer", JsonValue::str(DISCLAIMER)),
    ])
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir_name() -> String {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    format!("mrqc_web_{}_{}", std::process::id(), n)
}

fn record_timestamp() -> String {
    #[cfg(feature = "web")]
    {
        chrono::Local::now().format("%Y%m%d_%H%M%S").to_string()
    }
    #[cfg(not(feature = "web"))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let days = secs.div_euclid(86400);
        let rem = secs.rem_euclid(86400);
        let (y, mo, d) = crate::util::civil_from_days(days);
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            y,
            mo,
            d,
            rem / 3600,
            (rem % 3600) / 60,
            rem % 60
        )
    }
}

/// multipart 上传的病历部件 → 质控结论 JSON（与 CLI `run` 同源：同一套五节点流水线）。
pub fn handle_check_files(files: &[(String, Vec<u8>)]) -> Result<JsonValue, String> {
    let tmp = std::env::temp_dir().join(temp_dir_name());
    std::fs::create_dir_all(&tmp).map_err(|e| format!("临时目录创建失败：{}", e))?;
    for (filename, data) in files {
        let mut name = crate::util::py_path_name(filename);
        if name.is_empty() {
            name = "upload.txt".to_string();
        }
        if !name.to_lowercase().ends_with(".txt") {
            name.push_str(".txt");
        }
        let path = tmp.join(name);
        if let Err(e) = std::fs::write(&path, data) {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!("上传文件写入失败：{}", e));
        }
    }
    let tmp_str = tmp.to_string_lossy().to_string();
    let mut pipe = match build_pipeline(&tmp_str, "", true) {
        Ok(p) => p,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!("质控流水线失败：{}", e.message));
        }
    };
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    let _ = std::fs::remove_dir_all(&tmp);
    if pipe.success != Some(true) {
        let msg: Vec<String> = pipe
            .results
            .iter()
            .filter(|r| !r.ok)
            .map(|r| r.error.clone())
            .collect();
        return Err(format!("质控流水线失败：{}", msg.join("；")));
    }
    let card = ctx.card.clone().unwrap_or_default();
    let findings: Vec<JsonValue> = ctx.findings.iter().map(|f| f.to_json()).collect();
    Ok(JsonValue::obj(vec![
        (
            "record_id",
            JsonValue::str(format!("web_{}", record_timestamp())),
        ),
        ("patient", card.patient.to_json()),
        ("findings", JsonValue::Array(findings)),
        ("summary", ctx.summary.clone().unwrap_or(JsonValue::Null)),
        (
            "parse_warnings",
            JsonValue::Array(
                card.parse_warnings
                    .iter()
                    .map(|w| JsonValue::str(w.clone()))
                    .collect(),
            ),
        ),
        ("timings", ctx.timings_json()),
        ("disclaimer", JsonValue::str(DISCLAIMER)),
    ]))
}

pub fn error_detail_json(msg: &str) -> JsonValue {
    JsonValue::obj(vec![("detail", JsonValue::str(msg))])
}
