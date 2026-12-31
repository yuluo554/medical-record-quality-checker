//! 环境变量相关 LLM 行为（单独测试二进制，避免并行 env 干扰）。

use mrqc_core::llm::{llm_available, LlmClient, ENV_API_KEY, ENV_BASE_URL, ENV_MODEL, ENV_TIMEOUT};

fn clear() {
    for k in [ENV_BASE_URL, ENV_API_KEY, ENV_MODEL, ENV_TIMEOUT] {
        std::env::remove_var(k);
    }
}

#[test]
fn env_sequential_checks() {
    clear();
    assert!(!llm_available());
    std::env::set_var(ENV_BASE_URL, "http://x");
    std::env::set_var(ENV_API_KEY, "k");
    assert!(!llm_available()); // missing MODEL
    std::env::set_var(ENV_MODEL, "qwen-plus");
    if cfg!(feature = "llm") {
        assert!(llm_available());
    } else {
        assert!(!llm_available()); // feature llm not compiled: no network path
    }
    clear();

    std::env::set_var(ENV_TIMEOUT, "abc");
    let c = LlmClient::new(
        Some("http://mock/v1"),
        Some("k"),
        Some("m"),
        None,
        Some(0),
        Some(0.0),
    );
    assert_eq!(c.timeout, 60.0);
    std::env::set_var(ENV_TIMEOUT, "5");
    let c = LlmClient::new(
        Some("http://mock/v1"),
        Some("k"),
        Some("m"),
        None,
        Some(0),
        Some(0.0),
    );
    assert_eq!(c.timeout, 5.0);
    clear();
}
