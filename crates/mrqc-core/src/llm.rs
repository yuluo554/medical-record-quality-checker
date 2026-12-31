//! LLM 兜底层：低置信字段补抽 + 防幻觉回验 + 失败降级；客户端可选 feature `llm`（reqwest）。
//! 未启用 feature 或未配置环境变量时纯规则通路（零网络）。

use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

use organ_core::json::{self, format_float_python, write_py_string, JsonValue};

use crate::model::{Evidence, RecordCard};
use crate::parsers::PartTexts;
use crate::util::{char_len, prefix_chars, py_splitlines, py_strip, pystr};

pub const ENV_BASE_URL: &str = "MRQC_LLM_BASE_URL";
pub const ENV_API_KEY: &str = "MRQC_LLM_API_KEY";
pub const ENV_MODEL: &str = "MRQC_LLM_MODEL";
pub const ENV_TIMEOUT: &str = "MRQC_LLM_TIMEOUT";
pub const ENV_CONF_THRESHOLD: &str = "MRQC_LLM_CONF_THRESHOLD";

pub const DEFAULT_TIMEOUT: f64 = 60.0;
pub const DEFAULT_RETRIES: i32 = 2;
pub const DEFAULT_BACKOFF: f64 = 0.5;

pub const CONF_THRESHOLD: f64 = 0.8;
pub const EXTRACT_CONFIDENCE: f64 = 0.8;
pub const MAX_LINES_PER_PART: usize = 80;
pub const MAX_CANDIDATE_LINES: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmError(pub String);

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// 环境变量是否配置齐全（BASE_URL / API_KEY / MODEL）。未编译 `llm` feature 恒为 false。
pub fn llm_available() -> bool {
    if !cfg!(feature = "llm") {
        return false;
    }
    let get = |k: &str| std::env::var(k).map(|v| !v.is_empty()).unwrap_or(false);
    get(ENV_BASE_URL) && get(ENV_API_KEY) && get(ENV_MODEL)
}

fn env_timeout() -> f64 {
    match std::env::var(ENV_TIMEOUT) {
        Ok(raw) if !raw.is_empty() => raw.parse::<f64>().unwrap_or(DEFAULT_TIMEOUT),
        _ => DEFAULT_TIMEOUT,
    }
}

fn threshold() -> f64 {
    match std::env::var(ENV_CONF_THRESHOLD) {
        Ok(raw) if !raw.is_empty() => raw.parse::<f64>().unwrap_or(CONF_THRESHOLD),
        _ => CONF_THRESHOLD,
    }
}

// ---------------------------------------------------------------- json default dumps

/// `json.dumps(v, ensure_ascii=False)` (Python default separators ", " and ": ").
pub fn json_dumps_default(v: &JsonValue) -> String {
    let mut out = String::new();
    write_default(&mut out, v);
    out
}

fn write_default(out: &mut String, v: &JsonValue) {
    match v {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Int(i) => out.push_str(&i.to_string()),
        JsonValue::BigInt(s) => out.push_str(s),
        JsonValue::Float(f) => out.push_str(&format_float_python(*f)),
        JsonValue::Str(s) => write_py_string(out, s),
        JsonValue::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_default(out, item);
            }
            out.push(']');
        }
        JsonValue::Object(pairs) => {
            out.push('{');
            for (i, (k, val)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_py_string(out, k);
                out.push_str(": ");
                write_default(out, val);
            }
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------- truncated JSON repair

#[derive(Clone)]
struct Cut {
    pos: usize, // byte offset
    stack: Vec<char>,
    top_start: usize,
}

fn scan_json_prefix(s: &str) -> Vec<Cut> {
    let mut stack: Vec<char> = Vec::new();
    let mut in_str = false;
    let mut esc = false;
    let mut top_start: usize = 0;
    let mut has_top = false;
    let mut cuts: Vec<Cut> = Vec::new();
    for (i, ch) in s.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' | '[' => {
                if stack.is_empty() {
                    top_start = i;
                    has_top = true;
                }
                stack.push(ch);
            }
            '}' | ']' => {
                if stack.is_empty() {
                    break;
                }
                stack.pop();
                if !stack.is_empty() && has_top {
                    cuts.push(Cut {
                        pos: i + ch.len_utf8(),
                        stack: stack.clone(),
                        top_start,
                    });
                }
            }
            ',' if !stack.is_empty() && has_top => {
                cuts.push(Cut {
                    pos: i,
                    stack: stack.clone(),
                    top_start,
                });
            }
            _ => {}
        }
    }
    cuts
}

/// max_tokens 截断的 JSON 修复：只回收已完整闭合的前缀元素。
pub fn repair_truncated_json(text: Option<&str>) -> Option<JsonValue> {
    let text = text?;
    let mut s: &str = py_strip(text);
    if let Some(rest) = s.strip_prefix("```") {
        s = rest;
        if let Some(r2) = s.strip_prefix("json") {
            s = r2;
        }
        if let Some(idx) = s.rfind("```") {
            s = &s[..idx];
        }
        s = py_strip(s);
    }
    if let Ok(v) = json::parse(s) {
        return Some(v);
    }
    let mut cuts = scan_json_prefix(s);
    if cuts.len() > 500 {
        cuts = cuts[cuts.len() - 500..].to_vec();
    }
    for cut in cuts.iter().rev() {
        let mut closers = String::new();
        for c in cut.stack.iter().rev() {
            closers.push(if *c == '{' { '}' } else { ']' });
        }
        let candidate = format!("{}{}", &s[cut.top_start..cut.pos], closers);
        if let Ok(v) = json::parse(&candidate) {
            return Some(v);
        }
    }
    None
}

// ---------------------------------------------------------------- transport & client

#[derive(Debug, Clone)]
pub enum HttpError {
    Http { code: u16, reason: String },
    Network(String),
    Fatal(String),
}

pub trait HttpTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        timeout: f64,
    ) -> Result<JsonValue, HttpError>;
}

pub trait Sleeper {
    fn sleep(&self, seconds: f64);
}

pub struct RealSleeper;
impl Sleeper for RealSleeper {
    fn sleep(&self, seconds: f64) {
        if seconds > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
        }
    }
}

#[cfg(not(feature = "llm"))]
struct NoNetworkTransport;
#[cfg(not(feature = "llm"))]
impl HttpTransport for NoNetworkTransport {
    fn post_json(
        &self,
        _: &str,
        _: &[(&str, &str)],
        _: &str,
        _: f64,
    ) -> Result<JsonValue, HttpError> {
        Err(HttpError::Network(
            "LLM 支持未编译（cargo build --features llm）".to_string(),
        ))
    }
}

#[cfg(feature = "llm")]
struct ReqwestTransport;

#[cfg(feature = "llm")]
impl HttpTransport for ReqwestTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        timeout: f64,
    ) -> Result<JsonValue, HttpError> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs_f64(timeout.max(0.001)))
            .build()
            .map_err(|e| HttpError::Network(e.to_string()))?;
        let mut req = client.post(url).body(body.to_string());
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = match req.send() {
            Ok(r) => r,
            Err(e) => return Err(HttpError::Network(e.to_string())),
        };
        let status = resp.status();
        let text = resp.text().map_err(|e| HttpError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(HttpError::Http {
                code: status.as_u16(),
                reason: status.canonical_reason().unwrap_or("").to_string(),
            });
        }
        json::parse(&text).map_err(|e| HttpError::Fatal(format!("响应 JSON 解析失败：{}", e)))
    }
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: &str, content: &str) -> ChatMessage {
        ChatMessage {
            role: role.to_string(),
            content: content.to_string(),
        }
    }
    fn to_json(&self) -> JsonValue {
        JsonValue::obj(vec![
            ("role", JsonValue::str(self.role.clone())),
            ("content", JsonValue::str(self.content.clone())),
        ])
    }
}

/// OpenAI 兼容 chat/completions 客户端（重试/退避/qwen enable_thinking/JSON 截断修复）。
pub struct LlmClient {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout: f64,
    pub retries: i32,
    pub backoff: f64,
    transport: Box<dyn HttpTransport>,
    sleeper: Box<dyn Sleeper>,
}

impl LlmClient {
    pub fn new(
        base_url: Option<&str>,
        api_key: Option<&str>,
        model: Option<&str>,
        timeout: Option<f64>,
        retries: Option<i32>,
        backoff: Option<f64>,
    ) -> LlmClient {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let bu = base_url
            .map(|s| s.to_string())
            .unwrap_or_else(|| env(ENV_BASE_URL));
        let ak = api_key
            .map(|s| s.to_string())
            .unwrap_or_else(|| env(ENV_API_KEY));
        let md = model
            .map(|s| s.to_string())
            .unwrap_or_else(|| env(ENV_MODEL));
        let transport: Box<dyn HttpTransport> = {
            #[cfg(feature = "llm")]
            {
                Box::new(ReqwestTransport)
            }
            #[cfg(not(feature = "llm"))]
            {
                Box::new(NoNetworkTransport)
            }
        };
        LlmClient {
            base_url: bu.trim_end_matches('/').to_string(),
            api_key: ak,
            model: md,
            timeout: timeout.unwrap_or_else(env_timeout),
            retries: retries.unwrap_or(DEFAULT_RETRIES),
            backoff: backoff.unwrap_or(DEFAULT_BACKOFF),
            transport,
            sleeper: Box::new(RealSleeper),
        }
    }

    pub fn with_transport(mut self, transport: Box<dyn HttpTransport>) -> LlmClient {
        self.transport = transport;
        self
    }

    pub fn with_sleeper(mut self, sleeper: Box<dyn Sleeper>) -> LlmClient {
        self.sleeper = sleeper;
        self
    }

    pub fn chat(
        &self,
        messages: &[ChatMessage],
        json_mode: bool,
        max_tokens: Option<i64>,
    ) -> Result<String, LlmError> {
        if self.base_url.is_empty() || self.api_key.is_empty() || self.model.is_empty() {
            return Err(LlmError(format!(
                "LLM 未配置：请设置 {} / {} / {} 环境变量，或使用纯规则通路（未配置时流水线自动降级）",
                ENV_BASE_URL, ENV_API_KEY, ENV_MODEL
            )));
        }
        let mut payload = JsonValue::obj(vec![
            ("model", JsonValue::str(self.model.clone())),
            (
                "messages",
                JsonValue::Array(messages.iter().map(|m| m.to_json()).collect()),
            ),
            ("temperature", JsonValue::Float(0.0)),
        ]);
        if self.model.to_lowercase().contains("qwen") {
            payload.set("enable_thinking", JsonValue::Bool(false));
        }
        if let Some(mt) = max_tokens {
            if mt != 0 {
                payload.set("max_tokens", JsonValue::Int(mt));
            }
        }
        let url = format!("{}/chat/completions", self.base_url);
        let auth = format!("Bearer {}", self.api_key);
        let headers = [
            ("Content-Type", "application/json"),
            ("Authorization", auth.as_str()),
        ];
        let body = json_dumps_default(&payload);
        let mut last_err = String::new();
        for attempt in 1..=(self.retries + 1) {
            if attempt > 1 {
                self.sleeper.sleep(self.backoff * (attempt - 1) as f64);
            }
            match self
                .transport
                .post_json(&url, &headers, &body, self.timeout)
            {
                Ok(data) => return Self::extract_content(&data, json_mode),
                Err(HttpError::Http { code, reason }) => {
                    if code != 429 && code < 500 {
                        return Err(LlmError(format!(
                            "LLM 端点返回 HTTP {}（不重试，请检查 BASE_URL/API_KEY/MODEL）：{}",
                            code, reason
                        )));
                    }
                    last_err = format!("HTTP {}：{}", code, reason);
                }
                Err(HttpError::Network(msg)) => {
                    last_err = format!("网络错误或超时：{}", msg);
                }
                Err(HttpError::Fatal(msg)) => return Err(LlmError(msg)),
            }
        }
        Err(LlmError(format!(
            "LLM 调用重试耗尽（共 {} 次尝试）：{}",
            self.retries + 1,
            last_err
        )))
    }

    fn extract_content(data: &JsonValue, json_mode: bool) -> Result<String, LlmError> {
        let content = data
            .get("choices")
            .and_then(|c| c.get_idx(0))
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"));
        let content = match content {
            Some(JsonValue::Str(s)) => s.clone(),
            Some(other) => {
                return Err(LlmError(format!(
                    "LLM 响应 content 非字符串：{}",
                    other.py_repr()
                )))
            }
            None => {
                let raw = pystr(data);
                return Err(LlmError(format!(
                    "LLM 响应缺 choices[0].message.content：{}",
                    prefix_chars(&raw, 200)
                )));
            }
        };
        if !json_mode {
            return Ok(content);
        }
        match repair_truncated_json(Some(&content)) {
            Some(repaired) => Ok(json_dumps_default(&repaired)),
            None => Err(LlmError(format!(
                "LLM 输出 JSON 不可解析（截断修复失败）：{}",
                prefix_chars(&content, 200)
            ))),
        }
    }
}

/// Minimal client trait for the fallback pipeline (tests inject mocks).
pub trait ChatClient {
    fn chat(&self, messages: &[ChatMessage], json_mode: bool) -> Result<String, LlmError>;
}

impl ChatClient for LlmClient {
    fn chat(&self, messages: &[ChatMessage], json_mode: bool) -> Result<String, LlmError> {
        LlmClient::chat(self, messages, json_mode, None)
    }
}

// ================================================================ fallback pipeline

/// 可兜底叶子白名单（排除结构键 / 知识派生素材 / 复杂列表）。
const FIELD_WHITELIST: [(&str, &[&str]); 7] = [
    (
        "patient",
        &[
            "name",
            "gender",
            "age",
            "department",
            "bed",
            "admission_date",
            "discharge_date",
            "hospital_days",
        ],
    ),
    ("diagnoses", &["name"]),
    (
        "surgeries",
        &[
            "name",
            "start_time",
            "duration_min",
            "surgeon",
            "anesthesia",
            "incision_healing",
        ],
    ),
    (
        "medications",
        &[
            "drug_name",
            "dose",
            "dose_unit",
            "route",
            "frequency",
            "start_time",
            "stop_time",
        ],
    ),
    (
        "labs",
        &[
            "item_name",
            "value",
            "value_text",
            "unit",
            "abnormal_flag",
            "report_time",
        ],
    ),
    ("signatures", &["name", "date"]),
    ("timeline", &["time"]),
];

const NUMERIC_RANGES: [(&str, f64, f64); 5] = [
    ("age", 0.0, 150.0),
    ("hospital_days", 0.0, 3650.0),
    ("duration_min", 0.0, 1440.0),
    ("dose", 0.0, 10000.0),
    ("value", 0.0, 2000.0),
];

const TIME_LEAVES: [&str; 6] = [
    "admission_date",
    "discharge_date",
    "start_time",
    "stop_time",
    "report_time",
    "date",
];

fn section_part(section: &str) -> &'static str {
    match section {
        "patient" => "入院记录",
        "diagnoses" => "出院记录",
        "surgeries" => "手术记录",
        "medications" => "医嘱单",
        "labs" => "检验检查报告",
        "signatures" => "出院记录",
        "timeline" => "病程记录",
        _ => "",
    }
}

const FIELD_KEYWORDS: [&str; 26] = [
    "患者",
    "姓名",
    "性别",
    "年龄",
    "科室",
    "床号",
    "入院",
    "出院",
    "诊断",
    "手术",
    "术者",
    "麻醉",
    "切口",
    "医嘱",
    "用法",
    "频次",
    "检验",
    "检查",
    "报告",
    "参考范围",
    "危急",
    "签名",
    "医师",
    "时间",
    "检查所见",
    "主诉",
];

static DIGIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d").unwrap());
static DT_FULL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A\d{4}-\d{2}-\d{2} \d{2}:\d{2}\z").unwrap());

const SYSTEM_PROMPT: &str = "你是病历参数卡字段抽取助手。只输出一个 JSON 对象，不要输出任何解释文字。严格遵守：quote 必须是从候选行中逐字复制的连续子串，一字不改；原文没有的信息一律省略该字段，禁止编造、禁止推测。";

const OUTPUT_SPEC: &str = "输出 JSON 格式：\n{\"extractions\": [{\"field\": \"<待抽取字段之一>\", \"source_part\": \"<该行所属部件名>\", \"quote\": \"<候选行原文的逐字连续子串>\", \"value\": <抽取值>}]}\n要求：value 是结构化值——数字不带单位，时间用 YYYY-MM-DD HH:MM，文本逐字取自原文；无把握的字段直接省略，禁止编造。";

fn field_desc(leaf: &str) -> String {
    match leaf {
        "item_name" => "检查/检验项目名",
        "value" => "数值结果",
        "value_text" => "文本结果",
        "unit" => "单位",
        "abnormal_flag" => "异常标识（↑/↓/正常）",
        "report_time" => "报告时间（YYYY-MM-DD HH:MM）",
        "name" => "名称/姓名",
        "age" => "年龄（岁，整数）",
        "gender" => "性别",
        "department" => "科室",
        "bed" => "床号",
        "admission_date" => "入院时间",
        "discharge_date" => "出院时间",
        "hospital_days" => "住院天数（整数）",
        "dose" => "剂量数值",
        "dose_unit" => "剂量单位",
        "route" => "给药途径",
        "frequency" => "频次",
        "drug_name" => "药名",
        "start_time" => "开始时间",
        "stop_time" => "停止时间",
        "surgeon" => "术者",
        "anesthesia" => "麻醉方式",
        "incision_healing" => "切口愈合等级",
        "duration_min" => "手术时长（分钟，整数）",
        "date" => "签名日期",
        _ => return leaf.to_string(),
    }
    .to_string()
}

#[derive(Debug, Clone)]
pub struct FieldRef {
    pub path: String,
    pub section: String,
    pub index: Option<usize>,
    pub leaf: String,
    pub evidence_parts: Vec<String>,
}

/// 按白名单收集 confidence < threshold 的字段引用（渲染/解析部件顺序）。
pub fn low_confidence_fields(card: &RecordCard, threshold: f64) -> Vec<FieldRef> {
    let mut refs: Vec<FieldRef> = Vec::new();
    for (section, leaves) in FIELD_WHITELIST {
        if section == "patient" {
            for leaf in leaves {
                if let Some(fv) = card.get_leaf("patient", None, leaf) {
                    if fv.confidence < threshold {
                        refs.push(FieldRef {
                            path: format!("patient.{}", leaf),
                            section: "patient".to_string(),
                            index: None,
                            leaf: leaf.to_string(),
                            evidence_parts: fv.evidence.iter().map(|e| e.part.clone()).collect(),
                        });
                    }
                }
            }
        }
    }
    for section in [
        "diagnoses",
        "surgeries",
        "medications",
        "labs",
        "signatures",
        "timeline",
    ] {
        let leaves = FIELD_WHITELIST
            .iter()
            .find(|(s, _)| *s == section)
            .map(|(_, l)| *l)
            .unwrap_or(&[]);
        let count = match section {
            "diagnoses" => card.diagnoses.len(),
            "surgeries" => card.surgeries.len(),
            "medications" => card.medications.len(),
            "labs" => card.labs.len(),
            "signatures" => card.signatures.len(),
            _ => card.timeline.len(),
        };
        for i in 0..count {
            for leaf in leaves {
                if let Some(fv) = card.get_leaf(section, Some(i), leaf) {
                    if fv.confidence < threshold {
                        refs.push(FieldRef {
                            path: format!("{}[{}].{}", section, i, leaf),
                            section: section.to_string(),
                            index: Some(i),
                            leaf: leaf.to_string(),
                            evidence_parts: fv.evidence.iter().map(|e| e.part.clone()).collect(),
                        });
                    }
                }
            }
        }
    }
    refs
}

/// 候选行压缩：只保留含数字或领域关键词的行，部件/总量限量。
pub fn candidate_lines(part_texts: &PartTexts, parts: Option<&HashSet<String>>) -> String {
    let mut chunks: Vec<String> = Vec::new();
    let mut total = 0usize;
    for (part, text) in &part_texts.items {
        if let Some(filter) = parts {
            if !filter.contains(part) {
                continue;
            }
        }
        let mut kept: Vec<&str> = Vec::new();
        for ln in py_splitlines(text) {
            let ln = crate::util::py_rstrip(ln);
            if py_strip(ln).is_empty() {
                continue;
            }
            if DIGIT_RE.is_match(ln) || FIELD_KEYWORDS.iter().any(|k| ln.contains(k)) {
                kept.push(ln);
                if kept.len() >= MAX_LINES_PER_PART {
                    break;
                }
            }
        }
        if !kept.is_empty() {
            total += kept.len();
            chunks.push(format!("[{}]\n{}", part, kept.join("\n")));
        }
        if total >= MAX_CANDIDATE_LINES {
            chunks.push(format!(
                "（候选行已达上限 {}，其余省略）",
                MAX_CANDIDATE_LINES
            ));
            break;
        }
    }
    chunks.join("\n")
}

/// 组装抽取对话。
pub fn build_messages(refs: &[FieldRef], candidates_text: &str) -> Vec<ChatMessage> {
    let field_lines: Vec<String> = refs
        .iter()
        .map(|r| format!("- {}（{}）", r.path, field_desc(&r.leaf)))
        .collect();
    let user = format!(
        "待抽取字段（低置信度，需要从候选行中补抽）：\n{}\n\n候选行（[部件名] 行原文）：\n{}\n\n{}",
        field_lines.join("\n"),
        candidates_text,
        OUTPUT_SPEC
    );
    vec![
        ChatMessage::new("system", SYSTEM_PROMPT),
        ChatMessage::new("user", &user),
    ]
}

fn coerce_value(leaf: &str, value: Option<&JsonValue>) -> Option<JsonValue> {
    if let Some((_, lo, hi)) = NUMERIC_RANGES.iter().find(|(k, _, _)| *k == leaf) {
        let num = match value? {
            JsonValue::Bool(_) => return None,
            JsonValue::Int(i) => *i as f64,
            JsonValue::Float(f) => *f,
            JsonValue::Str(s) => s.trim().parse::<f64>().ok()?,
            _ => return None,
        };
        if !(*lo <= num && num <= *hi) {
            return None;
        }
        if num.fract() == 0.0 && num.abs() < 9.0e15 {
            Some(JsonValue::Int(num as i64))
        } else {
            Some(JsonValue::Float(num))
        }
    } else {
        let s = match value? {
            JsonValue::Str(s) => s,
            _ => return None,
        };
        let trimmed = py_strip(s).to_string();
        if trimmed.is_empty() {
            return None;
        }
        if TIME_LEAVES.contains(&leaf) && !DT_FULL.is_match(&trimmed) {
            return None;
        }
        Some(JsonValue::Str(trimmed))
    }
}

#[derive(Debug, Clone)]
pub struct FallbackStats {
    pub available: bool,
    pub reason: String,
    pub n_low_conf: usize,
    pub n_returned: usize,
    pub n_applied: usize,
    pub n_dropped_quote: usize,
    pub n_dropped_range: usize,
    pub n_dropped_other: usize,
}

impl Default for FallbackStats {
    fn default() -> Self {
        FallbackStats {
            available: true,
            reason: String::new(),
            n_low_conf: 0,
            n_returned: 0,
            n_applied: 0,
            n_dropped_quote: 0,
            n_dropped_range: 0,
            n_dropped_other: 0,
        }
    }
}

/// 低置信字段 LLM 兜底（原地写回 card），返回统计。
pub fn apply_fallback(
    card: &mut RecordCard,
    part_texts: &PartTexts,
    client: Option<&dyn ChatClient>,
    threshold_opt: Option<f64>,
) -> FallbackStats {
    let threshold = threshold_opt.unwrap_or_else(threshold);
    let mut stats = FallbackStats::default();
    let owned_client: Option<LlmClient>;
    let client_ref: &dyn ChatClient = match client {
        Some(c) => c,
        None => {
            if !llm_available() {
                stats.available = false;
                stats.reason = format!(
                    "LLM 未配置（{}/{}/{})",
                    ENV_BASE_URL, ENV_API_KEY, ENV_MODEL
                );
                return stats;
            }
            owned_client = Some(LlmClient::new(None, None, None, None, None, None));
            owned_client.as_ref().unwrap()
        }
    };

    let refs = low_confidence_fields(card, threshold);
    stats.n_low_conf = refs.len();
    if refs.is_empty() {
        return stats;
    }
    let mut parts: HashSet<String> = HashSet::new();
    for r in &refs {
        let sp = section_part(&r.section);
        if !sp.is_empty() {
            parts.insert(sp.to_string());
        }
        for p in &r.evidence_parts {
            if !p.is_empty() {
                parts.insert(p.clone());
            }
        }
    }
    let candidates = candidate_lines(part_texts, Some(&parts));
    let messages = build_messages(&refs, &candidates);
    let raw = match client_ref.chat(&messages, true) {
        Ok(r) => r,
        Err(e) => {
            stats.reason = format!("LLM 调用失败，降级纯规则通路：{}", e.0);
            return stats;
        }
    };
    let obj = match json::parse(&raw) {
        Ok(v) => v,
        Err(e) => {
            stats.reason = format!("LLM 输出 JSON 解析失败，降级纯规则通路：{}", e);
            return stats;
        }
    };
    let items = match (obj.as_object().is_some(), obj.get("extractions")) {
        (true, Some(JsonValue::Array(items))) => items.clone(),
        _ => {
            stats.reason = "LLM 输出不合契约（缺 extractions 数组），降级纯规则通路".to_string();
            return stats;
        }
    };
    stats.n_returned = items.len();
    for item in &items {
        apply_one(item, &refs, part_texts, &mut stats, card);
    }
    stats
}

fn apply_one(
    item: &JsonValue,
    refs: &[FieldRef],
    part_texts: &PartTexts,
    stats: &mut FallbackStats,
    card: &mut RecordCard,
) {
    if item.as_object().is_none() {
        stats.n_dropped_other += 1;
        return;
    }
    let field = match item.get("field") {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => {
            stats.n_dropped_other += 1;
            return;
        }
    };
    let ref_ = match refs.iter().find(|r| r.path == field) {
        Some(r) => r,
        None => {
            stats.n_dropped_other += 1;
            return;
        }
    };
    let source_part = match item.get("source_part") {
        Some(JsonValue::Str(s)) if part_texts.contains(s) => s.clone(),
        _ => {
            stats.n_dropped_other += 1;
            return;
        }
    };
    let quote = match item.get("quote") {
        Some(JsonValue::Str(s)) => s.clone(),
        _ => {
            stats.n_dropped_quote += 1;
            return;
        }
    };
    let text = part_texts.get(&source_part).unwrap_or("");
    if quote.is_empty() || !text.contains(&quote) {
        stats.n_dropped_quote += 1;
        return;
    }
    let new_value = match coerce_value(&ref_.leaf, item.get("value")) {
        Some(v) => v,
        None => {
            stats.n_dropped_range += 1;
            return;
        }
    };
    let ok = card.set_leaf(
        &ref_.section,
        ref_.index,
        &ref_.leaf,
        new_value,
        vec![Evidence::new(source_part, quote)],
        EXTRACT_CONFIDENCE,
    );
    if ok {
        stats.n_applied += 1;
    } else {
        stats.n_dropped_other += 1;
    }
}

#[allow(dead_code)]
fn _unused(s: &str) -> usize {
    char_len(s)
}
