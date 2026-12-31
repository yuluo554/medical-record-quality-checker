//! 知识库测试（port of tests/test_knowledge.py + tests/test_packaging.py 源码树断言）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mrqc_core::knowledge::*;
use mrqc_core::model::RecordCard;
use mrqc_core::parsers::PartTexts;
use mrqc_core::rules::*;
use organ_core::json::{self, JsonValue};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
fn raw_dir() -> PathBuf {
    repo_root().join("data/knowledge/raw")
}
fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}
fn block_docs() -> Vec<JsonValue> {
    block_file_texts()
        .iter()
        .map(|(_, t)| json::parse(t).unwrap())
        .collect()
}
fn rule_docs() -> Vec<JsonValue> {
    rule_file_texts()
        .iter()
        .map(|(_, t)| json::parse(t).unwrap())
        .collect()
}
fn all_blocks(docs: &[JsonValue]) -> Vec<(String, String, JsonValue)> {
    let mut out = Vec::new();
    for d in docs {
        let doc_no = d
            .get("document_no")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let src = d
            .get("source_file")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(JsonValue::Array(blocks)) = d.get("blocks") {
            for b in blocks {
                out.push((doc_no.clone(), src.clone(), b.clone()));
            }
        }
    }
    out
}
fn all_rules(docs: &[JsonValue]) -> Vec<JsonValue> {
    let mut out = Vec::new();
    for d in docs {
        if let Some(JsonValue::Array(rules)) = d.get("rules") {
            out.extend(rules.iter().cloned());
        }
    }
    out
}

#[test]
fn knowledge_counts_and_package_layout() {
    let s = knowledge_status();
    assert_eq!(s.rules, 33);
    assert_eq!(s.blocks, 42);
    assert_eq!(s.raw, 0); // legacy knowledge_dir()/raw does not exist -> 0
    assert_eq!(block_file_texts().len(), 5);
    assert_eq!(rule_file_texts().len(), 2);
    for (name, text) in block_file_texts().iter().chain(rule_file_texts().iter()) {
        assert!(!text.is_empty(), "{}", name);
        assert!(name.ends_with(".json"));
    }
}

#[test]
fn blocks_cover_all_five_documents() {
    let docs = block_docs();
    let got: BTreeSet<String> = docs
        .iter()
        .map(|d| d.get("document_no").unwrap().as_str().unwrap().to_string())
        .collect();
    let want: BTreeSet<String> = [
        "卫医政发〔2010〕11号",
        "国卫医发〔2018〕8号",
        "国卫医发〔2013〕31号",
        "国卫办医函〔2021〕28号",
        "国卫办医发〔2016〕24号",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(got, want);
}

#[test]
fn block_quotes_are_verbatim_substrings_of_raw() {
    for (doc_no, source, blk) in all_blocks(&block_docs()) {
        let rel = source.split_once('/').map(|(_, r)| r).unwrap_or(&source);
        let raw_path = raw_dir().join(rel);
        let raw = std::fs::read_to_string(&raw_path)
            .unwrap_or_else(|e| panic!("read {}: {}", raw_path.display(), e));
        let quote = blk.get("quote").unwrap().as_str().unwrap();
        assert!(raw.contains(quote), "引文非原文子串：{} {}", doc_no, quote);
        assert!(!blk.get("clause").unwrap().as_str().unwrap_or("").is_empty());
        assert!(!blk
            .get("block_id")
            .unwrap()
            .as_str()
            .unwrap_or("")
            .is_empty());
    }
}

#[test]
fn rules_load_and_meet_count_floor() {
    let engine = RuleEngine::builtin().unwrap();
    assert!(engine.rules.len() >= 30);
    let ids: BTreeSet<&str> = engine.rules.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids.len(), engine.rules.len());
}

#[test]
fn rules_come_from_json_with_basis_object() {
    let rules = all_rules(&rule_docs());
    assert!(rules.len() >= 30);
    for item in &rules {
        let b = item.get("basis").unwrap();
        assert!(b
            .get("document")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false));
        assert!(b
            .get("document_no")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false));
        assert!(b
            .get("clause")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false));
        assert!(b
            .get("quote")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false));
        let status = b.get("status").unwrap().as_str().unwrap();
        assert!(status == "已核对" || status == "待核对");
    }
}

#[test]
fn rule_basis_matches_block_word_for_word() {
    let mut index: BTreeMap<(String, String), String> = BTreeMap::new();
    for (doc_no, _, blk) in all_blocks(&block_docs()) {
        index.insert(
            (
                doc_no,
                blk.get("clause").unwrap().as_str().unwrap().to_string(),
            ),
            blk.get("quote").unwrap().as_str().unwrap().to_string(),
        );
    }
    for item in all_rules(&rule_docs()) {
        let b = item.get("basis").unwrap();
        let key = (
            b.get("document_no").unwrap().as_str().unwrap().to_string(),
            b.get("clause").unwrap().as_str().unwrap().to_string(),
        );
        assert!(
            index.contains_key(&key),
            "规则 {} 的依据条款未入库 blocks：{:?}",
            item.get("id").unwrap().py_repr(),
            key
        );
        assert_eq!(
            index.get(&key).unwrap(),
            b.get("quote").unwrap().as_str().unwrap()
        );
    }
}

#[test]
fn rules_cover_all_defect_ids() {
    let ids: BTreeSet<String> = all_rules(&rule_docs())
        .iter()
        .map(|r| r.get("id").unwrap().as_str().unwrap().to_string())
        .collect();
    for did in [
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
    ] {
        assert!(ids.contains(did), "missing rule {}", did);
    }
}

#[test]
fn rules_cover_all_seven_check_types() {
    let types: BTreeSet<String> = all_rules(&rule_docs())
        .iter()
        .map(|r| r.get("type").unwrap().as_str().unwrap().to_string())
        .collect();
    let want: BTreeSet<String> = CHECK_TYPES.iter().map(|s| s.to_string()).collect();
    assert_eq!(types, want);
}

#[test]
fn unverified_basis_rules_use_need_confirm_severity() {
    for item in all_rules(&rule_docs()) {
        let b = item.get("basis").unwrap();
        if b.get("status").unwrap().as_str().unwrap() == "待核对" {
            assert_eq!(
                item.get("severity").unwrap().as_str().unwrap(),
                "NEED_CONFIRM"
            );
        }
    }
}

#[test]
fn no_basis_rule_rejected() {
    let d = JsonValue::obj(vec![
        ("id", JsonValue::str("X-01")),
        ("name", JsonValue::str("n")),
        ("type", JsonValue::str("required_field")),
        ("severity", JsonValue::str("HIGH")),
        ("channel", JsonValue::str("formal")),
    ]);
    assert!(Rule::from_json(&d).is_err());
}

#[test]
fn real_rules_directory_is_loadable_via_engine_check() {
    let engine = RuleEngine::builtin().unwrap();
    let mut texts = PartTexts::new();
    texts.set("手术记录", "手术记录\n术后首次病程记录".to_string());
    let findings = engine.check(&RecordCard::default(), &texts);
    assert_eq!(findings.len(), engine.rules.len());
    assert!(findings.iter().all(|f| f.status == "pass"));
}

#[test]
fn rule_basis_has_review_anchors() {
    for item in all_rules(&rule_docs()) {
        let b = item.get("basis").unwrap();
        assert!(
            is_iso_date(b.get("reviewed_at").unwrap().as_str().unwrap()),
            "{}",
            item.get("id").unwrap().as_str().unwrap()
        );
        assert!(is_iso_date(b.get("next_review").unwrap().as_str().unwrap()));
        assert_eq!(
            b.get("review_interval").unwrap().as_str().unwrap(),
            "annual"
        );
    }
}

#[test]
fn block_has_status_and_reviewed_at() {
    for (_, _, blk) in all_blocks(&block_docs()) {
        assert_eq!(blk.get("status").unwrap().as_str().unwrap(), "已核对");
        assert!(is_iso_date(
            blk.get("reviewed_at").unwrap().as_str().unwrap()
        ));
    }
}

#[test]
fn knowledge_documents_have_review_anchors() {
    for sub in [block_docs(), rule_docs()] {
        for data in sub {
            assert!(is_iso_date(
                data.get("reviewed_at").unwrap().as_str().unwrap()
            ));
            assert!(is_iso_date(
                data.get("next_review").unwrap().as_str().unwrap()
            ));
        }
    }
}

#[test]
fn drugs_dictionary_matches_contract() {
    assert_eq!(ANTIBIOTIC_LEVELS.len(), 3);
    assert_eq!(BLOOD_PRODUCTS.len(), 5);
    assert_eq!(classify_drug("左氧氟沙星注射液"), (true, "限制级"));
    assert_eq!(classify_drug("未知药"), (false, ""));
    assert!(is_blood_product("去白细胞悬浮红细胞"));
    assert!(!is_blood_product("0.9%氯化钠注射液"));
}
