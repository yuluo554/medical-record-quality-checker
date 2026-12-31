//! 知识库层（blocks/rules 编译期内嵌 = 字节冻结随二进制）+ 药物字典。

use organ_core::json::{self, JsonValue};

pub const ANTIBIOTIC_LEVELS: [&str; 3] = ["非限制级", "限制级", "特殊使用级"];

/// 血液制品（供 C-BLOOD-01 术中用血闭环规则识别）
pub const BLOOD_PRODUCTS: [&str; 5] = [
    "去白细胞悬浮红细胞",
    "悬浮红细胞",
    "新鲜冰冻血浆",
    "机采血小板",
    "冷沉淀",
];

/// 医嘱单出现的药物 → 抗菌标记 + 分级（空串 = 非抗菌药物）
const DRUG_DB: [(&str, bool, &str); 12] = [
    ("注射用头孢呋辛钠", true, "非限制级"),
    ("阿奇霉素注射液", true, "非限制级"),
    ("左氧氟沙星注射液", true, "限制级"),
    ("头孢哌酮舒巴坦钠", true, "限制级"),
    ("甲硝唑注射液", true, "非限制级"),
    ("注射用亚胺培南西司他丁钠", true, "特殊使用级"),
    ("盐酸氨溴索注射液", false, ""),
    ("对乙酰氨基酚片", false, ""),
    ("0.9%氯化钠注射液", false, ""),
    ("5%葡萄糖注射液", false, ""),
    ("阿托品注射液", false, ""),
    ("苯巴比妥钠注射液", false, ""),
];

pub fn lookup_drug(drug_name: &str) -> Option<(bool, &'static str)> {
    let key = crate::util::py_strip(drug_name);
    DRUG_DB
        .iter()
        .find(|(n, _, _)| *n == key)
        .map(|(_, ab, lv)| (*ab, *lv))
}

/// 派生抗菌标记与分级；未收录药物按非抗菌处理（保守口径）。
pub fn classify_drug(drug_name: &str) -> (bool, &'static str) {
    lookup_drug(drug_name).unwrap_or((false, ""))
}

pub fn is_blood_product(drug_name: &str) -> bool {
    BLOOD_PRODUCTS.iter().any(|b| drug_name.contains(b))
}

// ---------------------------------------------------------------- embedded knowledge

pub const RULE_FILES: [(&str, &str); 2] = [
    (
        "formal_rules.json",
        include_str!("../../../src/mrqc/knowledge/data/rules/formal_rules.json"),
    ),
    (
        "integrity_rules.json",
        include_str!("../../../src/mrqc/knowledge/data/rules/integrity_rules.json"),
    ),
];

pub const BLOCK_FILES: [(&str, &str); 5] = [
    (
        "住院病案首页数据填写质量规范（暂行）.json",
        include_str!(
            "../../../src/mrqc/knowledge/data/blocks/住院病案首页数据填写质量规范（暂行）.json"
        ),
    ),
    (
        "医疗机构病历管理规定（2013年版）.json",
        include_str!(
            "../../../src/mrqc/knowledge/data/blocks/医疗机构病历管理规定（2013年版）.json"
        ),
    ),
    (
        "医疗质量安全核心制度要点.json",
        include_str!("../../../src/mrqc/knowledge/data/blocks/医疗质量安全核心制度要点.json"),
    ),
    (
        "病历书写基本规范.json",
        include_str!("../../../src/mrqc/knowledge/data/blocks/病历书写基本规范.json"),
    ),
    (
        "病案管理质量控制指标（2021年版）.json",
        include_str!(
            "../../../src/mrqc/knowledge/data/blocks/病案管理质量控制指标（2021年版）.json"
        ),
    ),
];

#[derive(Debug, Clone, Copy, Default)]
pub struct KnowledgeStatus {
    pub raw: usize,
    pub blocks: usize,
    pub rules: usize,
}

fn count_entries(text: &str, key: &str) -> usize {
    match json::parse(text) {
        Ok(JsonValue::Object(pairs)) => pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| match v {
                JsonValue::Array(items) => items.len(),
                _ => 0,
            })
            .unwrap_or(0),
        Ok(JsonValue::Array(items)) => items.len(),
        _ => 0,
    }
}

/// 知识库三层盘点（raw 与 legacy 同口径：knowledge data 目录下无 raw 子目录 → 0）。
pub fn knowledge_status() -> KnowledgeStatus {
    let mut blocks = 0usize;
    for (_, text) in BLOCK_FILES {
        blocks += count_entries(text, "blocks");
    }
    let mut rules = 0usize;
    for (_, text) in RULE_FILES {
        rules += count_entries(text, "rules");
    }
    KnowledgeStatus {
        raw: 0,
        blocks,
        rules,
    }
}

pub fn rule_file_texts() -> &'static [(&'static str, &'static str)] {
    &RULE_FILES
}

pub fn block_file_texts() -> &'static [(&'static str, &'static str)] {
    &BLOCK_FILES
}
