//! LLM 客户端 + 兜底管线测试（port of tests/test_llm_client.py + tests/test_llm_fallback.py, 全离线 mock）。

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use mrqc_core::llm::*;
use mrqc_core::model::*;
use mrqc_core::parsers::PartTexts;
use organ_core::json::{self, JsonValue};

#[derive(Clone)]
struct Captured {
    url: String,
    headers: Vec<(String, String)>,
    body: JsonValue,
    timeout: f64,
}

struct MockTransport {
    responses: RefCell<VecDeque<Result<JsonValue, HttpError>>>,
    calls: RefCell<Vec<Captured>>,
}

struct SharedTransport(Rc<MockTransport>);

impl HttpTransport for SharedTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &str,
        timeout: f64,
    ) -> Result<JsonValue, HttpError> {
        self.0.calls.borrow_mut().push(Captured {
            url: url.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: json::parse(body).unwrap_or(JsonValue::Null),
            timeout,
        });
        self.0
            .responses
            .borrow_mut()
            .pop_front()
            .unwrap_or(Err(HttpError::Network("no more mock responses".into())))
    }
}

struct MockSleeper {
    sleeps: Rc<RefCell<Vec<f64>>>,
}

impl Sleeper for MockSleeper {
    fn sleep(&self, seconds: f64) {
        self.sleeps.borrow_mut().push(seconds);
    }
}

fn ok_content(content: &str) -> Result<JsonValue, HttpError> {
    Ok(JsonValue::obj(vec![(
        "choices",
        JsonValue::Array(vec![JsonValue::obj(vec![(
            "message",
            JsonValue::obj(vec![("content", JsonValue::str(content))]),
        )])]),
    )]))
}

fn make_client(
    responses: Vec<Result<JsonValue, HttpError>>,
    model: &str,
    retries: i32,
    backoff: f64,
) -> (LlmClient, Rc<MockTransport>, Rc<RefCell<Vec<f64>>>) {
    let mock = Rc::new(MockTransport {
        responses: RefCell::new(responses.into_iter().collect()),
        calls: RefCell::new(Vec::new()),
    });
    let sleeps = Rc::new(RefCell::new(Vec::new()));
    let client = LlmClient::new(
        Some("http://mock/v1"),
        Some("test-key"),
        Some(model),
        Some(1.0),
        Some(retries),
        Some(backoff),
    )
    .with_transport(Box::new(SharedTransport(mock.clone())))
    .with_sleeper(Box::new(MockSleeper {
        sleeps: sleeps.clone(),
    }));
    (client, mock, sleeps)
}

fn msgs() -> Vec<ChatMessage> {
    vec![ChatMessage::new("user", "hi")]
}

fn json_text_eq(text: &str, expected: &str) -> bool {
    let a = json::parse(text).unwrap();
    let b = json::parse(expected).unwrap();
    a.to_python_compact() == b.to_python_compact()
}

// ---------------------------------------------------------------- client

#[test]
fn chat_unconfigured_raises_llm_error() {
    let client = LlmClient::new(Some(""), Some(""), Some(""), Some(1.0), Some(0), Some(0.0));
    let err = client.chat(&msgs(), true, None).unwrap_err();
    assert!(err.0.contains("MRQC_LLM_BASE_URL"));
    assert!(err.0.contains("未配置"));
}

#[test]
fn chat_posts_openai_compatible_payload() {
    let (client, mock, _) = make_client(vec![ok_content("{\"ok\": true}")], "qwen-plus", 2, 0.0);
    let out = client.chat(&msgs(), true, None).unwrap();
    assert!(json_text_eq(&out, "{\"ok\": true}"));
    let calls = mock.calls.borrow();
    let c = &calls[0];
    assert_eq!(c.url, "http://mock/v1/chat/completions");
    let auth = c
        .headers
        .iter()
        .find(|(k, _)| k == "Authorization")
        .unwrap()
        .1
        .clone();
    assert_eq!(auth, "Bearer test-key");
    assert_eq!(
        c.headers
            .iter()
            .find(|(k, _)| k == "Content-Type")
            .unwrap()
            .1,
        "application/json"
    );
    assert_eq!(c.body.get("model").unwrap().as_str(), Some("qwen-plus"));
    assert_eq!(
        c.body
            .get("messages")
            .unwrap()
            .get_idx(0)
            .unwrap()
            .get("content")
            .unwrap()
            .as_str(),
        Some("hi")
    );
    assert_eq!(
        c.body.get("enable_thinking").unwrap().as_bool(),
        Some(false)
    );
    assert_eq!(c.timeout, 1.0);
}

#[test]
fn chat_non_qwen_omits_enable_thinking() {
    let (client, mock, _) = make_client(vec![ok_content("{\"ok\": true}")], "gpt-4o", 2, 0.0);
    client.chat(&msgs(), true, None).unwrap();
    assert!(mock.calls.borrow()[0].body.get("enable_thinking").is_none());
}

#[test]
fn chat_max_tokens_passthrough() {
    let (client, mock, _) = make_client(vec![ok_content("{\"a\": 1}")], "qwen-plus", 2, 0.0);
    client.chat(&msgs(), true, Some(512)).unwrap();
    assert_eq!(
        mock.calls.borrow()[0]
            .body
            .get("max_tokens")
            .unwrap()
            .as_i64(),
        Some(512)
    );
}

#[test]
fn chat_retries_on_timeout_then_succeeds() {
    let (client, mock, _) = make_client(
        vec![
            Err(HttpError::Network("timed out".into())),
            Err(HttpError::Network("timed out".into())),
            ok_content("{\"ok\": 1}"),
        ],
        "qwen-plus",
        2,
        0.0,
    );
    let out = client.chat(&msgs(), true, None).unwrap();
    assert!(json_text_eq(&out, "{\"ok\": 1}"));
    assert_eq!(mock.calls.borrow().len(), 3);
}

#[test]
fn chat_raises_after_retries_exhausted() {
    let (client, mock, _) = make_client(
        vec![
            Err(HttpError::Network("connection refused".into())),
            Err(HttpError::Network("connection refused".into())),
            Err(HttpError::Network("connection refused".into())),
        ],
        "qwen-plus",
        2,
        0.0,
    );
    let err = client.chat(&msgs(), true, None).unwrap_err();
    assert_eq!(mock.calls.borrow().len(), 3);
    assert!(err.0.contains("重试耗尽"), "{}", err.0);
}

#[test]
fn chat_no_retry_on_http_4xx() {
    let (client, mock, _) = make_client(
        vec![Err(HttpError::Http {
            code: 401,
            reason: "Unauthorized".into(),
        })],
        "qwen-plus",
        2,
        0.0,
    );
    let err = client.chat(&msgs(), true, None).unwrap_err();
    assert_eq!(mock.calls.borrow().len(), 1);
    assert!(err.0.contains("401"), "{}", err.0);
}

#[test]
fn chat_retries_on_429_and_5xx() {
    for code in [429u16, 500, 503] {
        let (client, mock, _) = make_client(
            vec![
                Err(HttpError::Http {
                    code,
                    reason: "err".into(),
                }),
                Err(HttpError::Http {
                    code,
                    reason: "err".into(),
                }),
            ],
            "qwen-plus",
            1,
            0.0,
        );
        let err = client.chat(&msgs(), true, None).unwrap_err();
        assert_eq!(mock.calls.borrow().len(), 2, "code {}", code);
        assert!(err.0.contains("重试耗尽"));
    }
}

#[test]
fn chat_backoff_sleeps_between_attempts() {
    let (client, _mock, sleeps) = make_client(
        vec![
            Err(HttpError::Network("down".into())),
            Err(HttpError::Network("down".into())),
            Err(HttpError::Network("down".into())),
        ],
        "qwen-plus",
        2,
        0.5,
    );
    let _ = client.chat(&msgs(), true, None).unwrap_err();
    assert_eq!(*sleeps.borrow(), vec![0.5, 1.0]);
}

#[test]
fn chat_missing_content_raises() {
    let (client, _, _) = make_client(
        vec![Ok(JsonValue::obj(vec![(
            "choices",
            JsonValue::Array(vec![]),
        )]))],
        "qwen-plus",
        2,
        0.0,
    );
    let err = client.chat(&msgs(), true, None).unwrap_err();
    assert!(err.0.contains("choices[0].message.content"), "{}", err.0);
}

#[test]
fn chat_json_mode_returns_parseable_json() {
    let (client, _, _) = make_client(
        vec![ok_content("{\"extractions\": [{\"field\": \"a\"}]}")],
        "qwen-plus",
        2,
        0.0,
    );
    let out = client.chat(&msgs(), true, None).unwrap();
    let v = json::parse(&out).unwrap();
    assert_eq!(
        v.get("extractions")
            .unwrap()
            .get_idx(0)
            .unwrap()
            .get("field")
            .unwrap()
            .as_str(),
        Some("a")
    );
}

#[test]
fn chat_json_mode_repairs_truncated() {
    let truncated = "{\"extractions\": [{\"field\": \"labs[0].item_name\", \"value\": \"胸部正位片\"}, {\"field\": \"tr";
    let (client, _, _) = make_client(vec![ok_content(truncated)], "qwen-plus", 2, 0.0);
    let out = client.chat(&msgs(), true, None).unwrap();
    let v = json::parse(&out).unwrap();
    let arr = v.get("extractions").unwrap().as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(
        arr[0].get("field").unwrap().as_str(),
        Some("labs[0].item_name")
    );
    assert_eq!(arr[0].get("value").unwrap().as_str(), Some("胸部正位片"));
}

#[test]
fn chat_json_mode_unrepairable_raises() {
    let (client, _, _) = make_client(
        vec![ok_content("抱歉，我无法输出结构化结果。")],
        "qwen-plus",
        2,
        0.0,
    );
    let err = client.chat(&msgs(), true, None).unwrap_err();
    assert!(err.0.contains("不可解析"), "{}", err.0);
}

#[test]
fn chat_json_mode_false_returns_raw() {
    let (client, _, _) = make_client(vec![ok_content("纯文本回复")], "qwen-plus", 2, 0.0);
    assert_eq!(client.chat(&msgs(), false, None).unwrap(), "纯文本回复");
}

// ---------------------------------------------------------------- repair

fn j(text: &str) -> JsonValue {
    json::parse(text).unwrap()
}

#[test]
fn repair_passthrough_valid_json() {
    assert_eq!(
        repair_truncated_json(Some("{\"a\": 1}"))
            .unwrap()
            .to_python_compact(),
        j("{\"a\": 1}").to_python_compact()
    );
    assert_eq!(
        repair_truncated_json(Some("```json\n{\"a\": [1, 2]}\n```"))
            .unwrap()
            .to_python_compact(),
        j("{\"a\": [1, 2]}").to_python_compact()
    );
    assert_eq!(
        repair_truncated_json(Some("  [1, 2, 3]  "))
            .unwrap()
            .to_python_compact(),
        j("[1, 2, 3]").to_python_compact()
    );
}

#[test]
fn repair_salvages_closed_prefix() {
    assert_eq!(
        repair_truncated_json(Some("{\"xs\": [{\"a\": 1}, {\"b\": 2}, {\"c\": 3"))
            .unwrap()
            .to_python_compact(),
        j("{\"xs\": [{\"a\": 1}, {\"b\": 2}]}").to_python_compact()
    );
    assert_eq!(
        repair_truncated_json(Some("{\"a\": 1, \"b\": \"he"))
            .unwrap()
            .to_python_compact(),
        j("{\"a\": 1}").to_python_compact()
    );
    assert_eq!(
        repair_truncated_json(Some("{\"a\": [1, 2"))
            .unwrap()
            .to_python_compact(),
        j("{\"a\": [1]}").to_python_compact()
    );
    assert_eq!(
        repair_truncated_json(Some("结果如下：{\"a\": [{\"x\": \"y\"}, {\"z\": \"w\""))
            .unwrap()
            .to_python_compact(),
        j("{\"a\": [{\"x\": \"y\"}]}").to_python_compact()
    );
}

#[test]
fn repair_unsalvageable_returns_none() {
    assert!(repair_truncated_json(Some("{\"a\": \"无闭合")).is_none());
    assert!(repair_truncated_json(Some("")).is_none());
    assert!(repair_truncated_json(None).is_none());
    assert!(repair_truncated_json(Some("不是 JSON")).is_none());
}

// ---------------------------------------------------------------- fallback

const LABS_TEXT: &str =
    "检验检查报告\n【影像】\n报告时间：2026-09-30 08:00\n检查所见：双肺纹理增粗，未见明显实变。\n";

fn part_texts() -> PartTexts {
    let mut pt = PartTexts::new();
    pt.set("检验检查报告", LABS_TEXT.to_string());
    pt
}

fn low_conf_card() -> RecordCard {
    let mut card = RecordCard::default();
    let quote = "检查所见：双肺纹理增粗，未见明显实变。";
    card.labs.push(LabResult {
        item_name: Some(
            FieldValue::new(
                JsonValue::str("影像"),
                "",
                0.6,
                vec![Evidence::new("检验检查报告", quote)],
            )
            .unwrap(),
        ),
        value_text: Some(FieldValue::with_evidence(
            JsonValue::str("双肺纹理增粗，未见明显实变。"),
            "检验检查报告",
            quote,
        )),
        ..Default::default()
    });
    card
}

struct MockChatClient {
    calls: RefCell<Vec<Vec<ChatMessage>>>,
    response: Result<String, LlmError>,
}

impl ChatClient for MockChatClient {
    fn chat(&self, messages: &[ChatMessage], _json_mode: bool) -> Result<String, LlmError> {
        self.calls.borrow_mut().push(messages.to_vec());
        self.response.clone()
    }
}

fn reply_client(extractions: Vec<JsonValue>) -> MockChatClient {
    let obj = JsonValue::obj(vec![("extractions", JsonValue::Array(extractions))]);
    MockChatClient {
        calls: RefCell::new(Vec::new()),
        response: Ok(json_dumps_default(&obj)),
    }
}

fn raw_client(raw: &str) -> MockChatClient {
    MockChatClient {
        calls: RefCell::new(Vec::new()),
        response: Ok(raw.to_string()),
    }
}

fn err_client(msg: &str) -> MockChatClient {
    MockChatClient {
        calls: RefCell::new(Vec::new()),
        response: Err(LlmError(msg.to_string())),
    }
}

#[test]
fn only_low_confidence_fields_trigger() {
    let mut card = low_conf_card();
    card.labs.push(LabResult {
        item_name: Some(FieldValue::with_evidence(
            JsonValue::str("白细胞计数"),
            "检验检查报告",
            "x",
        )),
        ..Default::default()
    });
    let refs = low_confidence_fields(&card, 0.8);
    let paths: Vec<&str> = refs.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, vec!["labs[0].item_name"]);
}

#[test]
fn threshold_param_controls_trigger() {
    let card = low_conf_card();
    assert!(low_confidence_fields(&card, 0.5).is_empty());
    assert!(low_confidence_fields(&card, 0.6).is_empty());
    assert_eq!(low_confidence_fields(&card, 0.7).len(), 1);
}

#[test]
fn high_confidence_card_skips_llm_entirely() {
    let mut card = RecordCard::default();
    card.patient.name = Some(FieldValue::of(JsonValue::str("张三")));
    let mock = reply_client(vec![]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert!(mock.calls.borrow().is_empty());
    assert_eq!(stats.n_low_conf, 0);
}

#[test]
fn candidate_lines_compression() {
    let text =
        "入院记录\n姓名：张三\n主诉：咳嗽咳痰 3 天。\n这段是完全无关的抒情文字。\n既往体健。";
    let mut pt = PartTexts::new();
    pt.set("入院记录", text.to_string());
    let out = candidate_lines(&pt, None);
    assert!(out.contains("姓名：张三"));
    assert!(out.contains("咳嗽咳痰 3 天"));
    assert!(!out.contains("抒情文字"));
}

#[test]
fn candidate_lines_caps() {
    let lines: Vec<String> = (0..MAX_LINES_PER_PART + 20)
        .map(|i| format!("检查所见：第 {} 层未见异常。", i))
        .collect();
    let mut pt = PartTexts::new();
    pt.set("检验检查报告", lines.join("\n"));
    let out = candidate_lines(&pt, None);
    assert_eq!(out.matches("检查所见").count(), MAX_LINES_PER_PART);
}

#[test]
fn candidate_lines_total_cap() {
    let part: String = (0..MAX_LINES_PER_PART)
        .map(|i| format!("床号 {}", i))
        .collect::<Vec<_>>()
        .join("\n");
    let mut pt = PartTexts::new();
    for p in ["入院记录", "病程记录", "出院记录", "医嘱单"] {
        pt.set(p, part.clone());
    }
    let all: std::collections::HashSet<String> = pt.items.iter().map(|(k, _)| k.clone()).collect();
    let out = candidate_lines(&pt, Some(&all));
    assert!(out.matches("床号").count() <= MAX_CANDIDATE_LINES);
    assert!(out.contains("候选行已达上限"));
}

#[test]
fn happy_path_applies_extraction() {
    let mut card = low_conf_card();
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].item_name")),
        ("source_part", JsonValue::str("检验检查报告")),
        (
            "quote",
            JsonValue::str("检查所见：双肺纹理增粗，未见明显实变。"),
        ),
        ("value", JsonValue::str("胸部正位片")),
    ])]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_applied, 1);
    assert_eq!(stats.n_low_conf, 1);
    let fv = card.labs[0].item_name.as_ref().unwrap();
    assert_eq!(fv.value, JsonValue::str("胸部正位片"));
    assert_eq!(fv.confidence, EXTRACT_CONFIDENCE);
    assert!(LABS_TEXT.contains(&fv.evidence[0].quote));
    let calls = mock.calls.borrow();
    let user_msg = &calls[0][1].content;
    assert!(user_msg.contains("labs[0].item_name"));
    assert!(user_msg.contains("[检验检查报告]"));
}

#[test]
fn hallucinated_quote_dropped() {
    let mut card = low_conf_card();
    let before = card.labs[0].item_name.as_ref().unwrap().to_json();
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].item_name")),
        ("source_part", JsonValue::str("检验检查报告")),
        (
            "quote",
            JsonValue::str("本报告由AI自动生成，项目名称：胸部正位片"),
        ),
        ("value", JsonValue::str("胸部正位片")),
    ])]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_dropped_quote, 1);
    assert_eq!(stats.n_applied, 0);
    assert_eq!(card.labs[0].item_name.as_ref().unwrap().to_json(), before);
}

#[test]
fn partial_quote_dropped() {
    let mut card = low_conf_card();
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].item_name")),
        ("source_part", JsonValue::str("检验检查报告")),
        (
            "quote",
            JsonValue::str("检查所见：双肺纹理增粗，未见明显实变。报告清晰。"),
        ),
        ("value", JsonValue::str("胸部正位片")),
    ])]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_dropped_quote, 1);
    assert_eq!(stats.n_applied, 0);
}

#[test]
fn numeric_range_dropped() {
    let mut card = low_conf_card();
    card.labs[0].value = Some(FieldValue::new(JsonValue::Null, "", 0.6, vec![]).unwrap());
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].value")),
        ("source_part", JsonValue::str("检验检查报告")),
        (
            "quote",
            JsonValue::str("检查所见：双肺纹理增粗，未见明显实变。"),
        ),
        ("value", JsonValue::Int(99999)),
    ])]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_dropped_range, 1);
    assert_eq!(stats.n_applied, 0);
    assert!(matches!(
        card.labs[0].value.as_ref().unwrap().value,
        JsonValue::Null
    ));
}

#[test]
fn numeric_string_converted_and_applied() {
    let mut card = low_conf_card();
    card.labs[0].value = Some(FieldValue::new(JsonValue::Null, "", 0.6, vec![]).unwrap());
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].value")),
        ("source_part", JsonValue::str("检验检查报告")),
        (
            "quote",
            JsonValue::str("检查所见：双肺纹理增粗，未见明显实变。"),
        ),
        ("value", JsonValue::str("130")),
    ])]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_applied, 1);
    assert_eq!(
        card.labs[0].value.as_ref().unwrap().value,
        JsonValue::Int(130)
    );
}

#[test]
fn time_format_dropped() {
    let mut card = low_conf_card();
    card.labs[0].report_time = Some(FieldValue::new(JsonValue::Null, "", 0.6, vec![]).unwrap());
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].report_time")),
        ("source_part", JsonValue::str("检验检查报告")),
        ("quote", JsonValue::str("报告时间：2026-09-30 08:00")),
        ("value", JsonValue::str("2026年9月30日")),
    ])]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_dropped_range, 1);
    assert_eq!(stats.n_applied, 0);
}

#[test]
fn unknown_field_and_part_dropped() {
    let mut card = low_conf_card();
    let mock = reply_client(vec![
        JsonValue::obj(vec![
            ("field", JsonValue::str("labs[5].item_name")),
            ("source_part", JsonValue::str("检验检查报告")),
            (
                "quote",
                JsonValue::str("检查所见：双肺纹理增粗，未见明显实变。"),
            ),
            ("value", JsonValue::str("x")),
        ]),
        JsonValue::obj(vec![
            ("field", JsonValue::str("labs[0].item_name")),
            ("source_part", JsonValue::str("手术记录")),
            ("quote", JsonValue::str("检查所见")),
            ("value", JsonValue::str("x")),
        ]),
    ]);
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert_eq!(stats.n_dropped_other, 2);
    assert_eq!(stats.n_applied, 0);
}

#[test]
fn knowledge_derived_fields_not_requested() {
    let mut card = low_conf_card();
    card.labs[0].is_critical =
        Some(FieldValue::new(JsonValue::Bool(true), "", 0.3, vec![]).unwrap());
    let refs = low_confidence_fields(&card, 0.8);
    assert!(refs
        .iter()
        .all(|r| !["is_critical", "icd10", "purpose"].contains(&r.leaf.as_str())));
}

#[test]
fn unconfigured_env_degrades() {
    let mut card = low_conf_card();
    let stats = apply_fallback(&mut card, &part_texts(), None, None);
    if !cfg!(feature = "llm") {
        assert!(!stats.available);
        assert!(stats.reason.contains("未配置"), "{}", stats.reason);
    }
    // With feature llm and clean env it also degrades; when env is configured this
    // test is skipped by CI (no network env in CI).
    if !stats.available {
        assert!(stats.reason.contains("未配置"));
        assert_eq!(
            card.labs[0].item_name.as_ref().unwrap().value,
            JsonValue::str("影像")
        );
    }
}

#[test]
fn llm_error_degrades_to_rule_path() {
    let mut card = low_conf_card();
    let mock = err_client("LLM 调用重试耗尽（共 3 次尝试）：网络错误或超时");
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert!(stats.available);
    assert!(stats.reason.contains("降级纯规则通路"));
    assert_eq!(
        card.labs[0].item_name.as_ref().unwrap().value,
        JsonValue::str("影像")
    );
}

#[test]
fn corrupted_json_degrades() {
    let mut card = low_conf_card();
    let mock = raw_client("这不是 JSON，模型跑飞了。");
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert!(stats.reason.contains("JSON 解析失败"), "{}", stats.reason);
    assert_eq!(
        card.labs[0].item_name.as_ref().unwrap().value,
        JsonValue::str("影像")
    );
}

#[test]
fn structural_mismatch_degrades() {
    let mut card = low_conf_card();
    let mock = MockChatClient {
        calls: RefCell::new(Vec::new()),
        response: Ok(json_dumps_default(&JsonValue::obj(vec![(
            "结果",
            JsonValue::str("其它结构"),
        )]))),
    };
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert!(stats.reason.contains("extractions"), "{}", stats.reason);
    assert_eq!(stats.n_applied, 0);
}

#[test]
fn truncated_json_from_mock_degrades() {
    let mut card = low_conf_card();
    let mock = raw_client("{\"extractions\": [{\"field\": \"labs[0]");
    let stats = apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert!(stats.reason.contains("JSON 解析失败"), "{}", stats.reason);
}

#[test]
fn extract_confidence_equals_threshold_no_loop() {
    assert_eq!(EXTRACT_CONFIDENCE, CONF_THRESHOLD);
    let mut card = low_conf_card();
    let mock = reply_client(vec![JsonValue::obj(vec![
        ("field", JsonValue::str("labs[0].item_name")),
        ("source_part", JsonValue::str("检验检查报告")),
        (
            "quote",
            JsonValue::str("检查所见：双肺纹理增粗，未见明显实变。"),
        ),
        ("value", JsonValue::str("胸部正位片")),
    ])]);
    apply_fallback(&mut card, &part_texts(), Some(&mock), None);
    assert!(low_confidence_fields(&card, CONF_THRESHOLD).is_empty());
}
