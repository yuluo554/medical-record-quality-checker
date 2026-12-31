//! mrqc CLI：argparse 兼容的五个 legacy 子命令（demo/parse/check/run/benchmark）
//! + 两个 Rust 扩展隐藏子命令（datagen / web）。

use mrqc_core::datagen::{generate_clean, generate_paired, verify_dataset};
use mrqc_core::eval::{evaluate_dataset, evaluate_detect, strip_details};
use mrqc_core::knowledge::knowledge_status;
use mrqc_core::llm::{llm_available, LlmError};
use mrqc_core::model::{FieldValue, PatientInfo, RecordCard};
use mrqc_core::parsers::{
    load_part_texts, parse_record_dir, parse_texts, registered_parts, PartTexts,
};
use mrqc_core::pipeline::{build_pipeline, run_llm_fallback, summarize, Ctx, Pipeline};
use mrqc_core::report::docx_available;
use mrqc_core::rules::RuleEngine;
use mrqc_core::util::{py_path_name, py_path_str, pystr};
use mrqc_core::web::web_available;
use mrqc_core::web_logic;
use organ_core::json::JsonValue;
use organ_core::num::py_format_fixed;
use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const ROOT_USAGE: &str = "usage: mrqc [-h] [--version] {demo,parse,check,run,benchmark} ...";

const ROOT_HELP: &str = "usage: mrqc [-h] [--version] {demo,parse,check,run,benchmark} ...\n\n出院病历内涵质控智能审核系统（形式+内涵双通道质控，规则优先，LLM 兜底）\n\npositional arguments:\n  {demo,parse,check,run,benchmark}\n    demo                架构自检演示（骨架即可用）\n    parse               病历部件目录 → 病历参数卡 JSON\n    check               病历部件目录 → 质控结论 JSON\n    run                 端到端：解析 → LLM 兜底 → 质控 → 汇总 → 导出\n    benchmark           内置评测基准（parse = 解析 F1；detect = 端到端检出）\n\noptions:\n  -h, --help            show this help message and exit\n  --version             show program's version number and exit\n";

const DEMO_USAGE: &str = "usage: mrqc demo [-h]";
const DEMO_HELP: &str =
    "usage: mrqc demo [-h]\n\noptions:\n  -h, --help  show this help message and exit\n";

const PARSE_USAGE: &str = "usage: mrqc parse [-h] --input INPUT";
const PARSE_HELP: &str = "usage: mrqc parse [-h] --input INPUT\n\noptions:\n  -h, --help     show this help message and exit\n  --input INPUT  病历部件集合目录（含 *.txt）\n";

const CHECK_USAGE: &str = "usage: mrqc check [-h] --input INPUT";
const CHECK_HELP: &str = "usage: mrqc check [-h] --input INPUT\n\noptions:\n  -h, --help     show this help message and exit\n  --input INPUT  病历部件集合目录（含 *.txt）\n";

const RUN_USAGE: &str = "usage: mrqc run [-h] --input INPUT [--report REPORT]";
const RUN_HELP: &str = "usage: mrqc run [-h] --input INPUT [--report REPORT]\n\noptions:\n  -h, --help       show this help message and exit\n  --input INPUT    病历部件集合目录（含 *.txt）\n  --report REPORT  输出 docx 报告路径（可选，需 report 组件）\n";

const BENCH_USAGE: &str = "usage: mrqc benchmark [-h] [--data DATA] [--min-f1 MIN_F1]\n                      [--min-detection-rate MIN_DETECTION_RATE]\n                      [{,parse,detect}]";
const BENCH_HELP: &str = "usage: mrqc benchmark [-h] [--data DATA] [--min-f1 MIN_F1]\n                      [--min-detection-rate MIN_DETECTION_RATE]\n                      [{,parse,detect}]\n\npositional arguments:\n  {,parse,detect}       基准名；parse = 解析 F1（对 data/samples ↔ truth.json），detect\n                        = 端到端检出（对 data/paired ↔ defects.json）\n\noptions:\n  -h, --help            show this help message and exit\n  --data DATA           病历数据集目录（默认：parse→data/samples，detect→data/paired）\n  --min-f1 MIN_F1       parse 基准 F1 门槛（默认 0.95，低于则退出码 1）\n  --min-detection-rate MIN_DETECTION_RATE\n                        detect 基准主缺陷检出率门槛（默认 0.95，另含误报 0 硬门槛）\n";

const DATAGEN_USAGE: &str = "usage: mrqc datagen [-h] [--out OUT] [--count COUNT] [--seed SEED] [--paired]\n                    [--per-defect PER_DEFECT] [--clean-controls CLEAN_CONTROLS]\n                    [--verify [DIR ...]]";
const DATAGEN_HELP: &str = "usage: mrqc datagen [-h] [--out OUT] [--count COUNT] [--seed SEED] [--paired]\n                    [--per-defect PER_DEFECT] [--clean-controls CLEAN_CONTROLS]\n                    [--verify [DIR ...]]\n\n合成病历生成器（Rust 入口，等价 python -m mrqc.datagen）：固定 seed 产出带真值样本\n\noptions:\n  -h, --help            show this help message and exit\n  --out OUT             输出数据集目录（如 data/samples）\n  --count COUNT         干净集份数（按 3 病种均分）\n  --seed SEED           确定性随机种子\n  --paired              生成注入缺陷配对集（默认干净集）\n  --per-defect PER_DEFECT\n                        每类缺陷注入份数（配对模式）\n  --clean-controls CLEAN_CONTROLS\n                        配对模式干净对照份数\n  --verify [DIR ...]    对数据集目录做 truth 对账（不给 --out 时使用）\n";

const WEB_USAGE: &str = "usage: mrqc web [-h] [--host HOST] [--port PORT]";
const WEB_HELP: &str = "usage: mrqc web [-h] [--host HOST] [--port PORT]\n\noptions:\n  -h, --help     show this help message and exit\n  --host HOST    监听地址（默认 127.0.0.1）\n  --port PORT    监听端口（默认 8000）\n";

// ---------------------------------------------------------------- argparse emulation

#[derive(Clone, Copy, PartialEq)]
enum OptKind {
    Str,
    Float,
}

struct OptSpec {
    name: &'static str,
    kind: OptKind,
    required: bool,
}

struct PosSpec {
    name: &'static str,
    default: &'static str,
    choices: Option<&'static [&'static str]>,
}

struct SubSpec {
    prog: &'static str,
    usage: &'static str,
    help: &'static str,
    opts: &'static [OptSpec],
    positional: Option<PosSpec>,
}

#[derive(Default, Clone, Debug)]
struct Parsed {
    values: Vec<(&'static str, String)>,
    positional: Option<String>,
}

impl Parsed {
    fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.as_str())
    }
}

static NEG_NUM_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\A-\s*(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?\z").unwrap());

fn sub_error(stderr: &mut String, spec: &SubSpec, msg: &str) -> i32 {
    stderr.push_str(spec.usage);
    stderr.push('\n');
    stderr.push_str(&format!("{}: error: {}\n", spec.prog, msg));
    2
}

fn root_error(stderr: &mut String, msg: &str) -> i32 {
    stderr.push_str(ROOT_USAGE);
    stderr.push('\n');
    stderr.push_str(&format!("mrqc: error: {}\n", msg));
    2
}

fn looks_like_option_value(next: &str) -> bool {
    if !next.starts_with('-') {
        return true;
    }
    if next == "-" {
        return true;
    }
    NEG_NUM_RE.is_match(next)
}

/// Emulates argparse parsing for a subcommand. Returns Err(exit_code) after
/// writing help or error output to the buffers.
fn parse_sub(
    spec: &SubSpec,
    args: &[String],
    stdout: &mut String,
    stderr: &mut String,
) -> Result<Parsed, i32> {
    let mut parsed = Parsed::default();
    if let Some(pos) = &spec.positional {
        parsed.positional = Some(pos.default.to_string());
    }
    let mut extras: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let tok = &args[i];
        if tok == "-h" || tok == "--help" {
            stdout.push_str(spec.help);
            return Err(0);
        }
        if let Some(rest) = tok.strip_prefix("--") {
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (format!("--{}", n), Some(v.to_string())),
                None => (format!("--{}", rest), None),
            };
            if let Some(opt) = spec.opts.iter().find(|o| o.name == name) {
                let value = match inline {
                    Some(v) => v,
                    None => {
                        let next = args.get(i + 1);
                        match next {
                            Some(v) if looks_like_option_value(v) => {
                                i += 1;
                                v.clone()
                            }
                            _ => {
                                return Err(sub_error(
                                    stderr,
                                    spec,
                                    &format!("argument {}: expected one argument", name),
                                ));
                            }
                        }
                    }
                };
                match opt.kind {
                    OptKind::Float => {
                        if value.trim().parse::<f64>().is_err() {
                            return Err(sub_error(
                                stderr,
                                spec,
                                &format!(
                                    "argument {}: invalid float value: {}",
                                    name,
                                    organ_core::json::py_repr_str(&value)
                                ),
                            ));
                        }
                    }
                    OptKind::Str => {}
                }
                parsed.values.push((opt.name, value));
            } else if name == "--version" && spec.prog == "mrqc" {
                stdout.push_str(&format!("mrqc {}\n", VERSION));
                return Err(0);
            } else {
                extras.push(tok.clone());
            }
        } else if tok.starts_with('-') && tok != "-" {
            extras.push(tok.clone());
        } else if let Some(pos) = &spec.positional {
            if parsed.positional.as_deref() == Some(pos.default)
                && !parsed.values.iter().any(|(k, _)| *k == "__pos__")
            {
                parsed.positional = Some(tok.clone());
                parsed.values.push(("__pos__", tok.clone()));
            } else {
                extras.push(tok.clone());
            }
        } else {
            extras.push(tok.clone());
        }
        i += 1;
    }
    // positional choices validation (argparse validates choice at consume time)
    if let Some(pos) = &spec.positional {
        if let Some(choices) = pos.choices {
            let val = parsed.positional.clone().unwrap_or_default();
            if !choices.contains(&val.as_str()) {
                let choose: Vec<String> = choices
                    .iter()
                    .map(|c| organ_core::json::py_repr_str(c))
                    .collect();
                return Err(sub_error(
                    stderr,
                    spec,
                    &format!(
                        "argument {}: invalid choice: {} (choose from {})",
                        pos.name,
                        organ_core::json::py_repr_str(&val),
                        choose.join(", ")
                    ),
                ));
            }
        }
    }
    // required options
    let missing: Vec<&str> = spec
        .opts
        .iter()
        .filter(|o| o.required && parsed.value(o.name).is_none())
        .map(|o| o.name)
        .collect();
    if !missing.is_empty() {
        return Err(sub_error(
            stderr,
            spec,
            &format!(
                "the following arguments are required: {}",
                missing.join(", ")
            ),
        ));
    }
    if !extras.is_empty() {
        return Err(root_error(
            stderr,
            &format!("unrecognized arguments: {}", extras.join(" ")),
        ));
    }
    Ok(parsed)
}

static NO_OPTS: [OptSpec; 0] = [];
static INPUT_OPT: [OptSpec; 1] = [OptSpec {
    name: "--input",
    kind: OptKind::Str,
    required: true,
}];
static RUN_OPTS: [OptSpec; 2] = [
    OptSpec {
        name: "--input",
        kind: OptKind::Str,
        required: true,
    },
    OptSpec {
        name: "--report",
        kind: OptKind::Str,
        required: false,
    },
];
static BENCH_OPTS: [OptSpec; 3] = [
    OptSpec {
        name: "--data",
        kind: OptKind::Str,
        required: false,
    },
    OptSpec {
        name: "--min-f1",
        kind: OptKind::Float,
        required: false,
    },
    OptSpec {
        name: "--min-detection-rate",
        kind: OptKind::Float,
        required: false,
    },
];
const BENCH_CHOICES: [&str; 3] = ["", "parse", "detect"];

fn demo_spec() -> SubSpec {
    SubSpec {
        prog: "mrqc demo",
        usage: DEMO_USAGE,
        help: DEMO_HELP,
        opts: &NO_OPTS,
        positional: None,
    }
}
fn parse_spec() -> SubSpec {
    SubSpec {
        prog: "mrqc parse",
        usage: PARSE_USAGE,
        help: PARSE_HELP,
        opts: &INPUT_OPT,
        positional: None,
    }
}
fn check_spec() -> SubSpec {
    SubSpec {
        prog: "mrqc check",
        usage: CHECK_USAGE,
        help: CHECK_HELP,
        opts: &INPUT_OPT,
        positional: None,
    }
}
fn run_spec() -> SubSpec {
    SubSpec {
        prog: "mrqc run",
        usage: RUN_USAGE,
        help: RUN_HELP,
        opts: &RUN_OPTS,
        positional: None,
    }
}
fn bench_spec() -> SubSpec {
    SubSpec {
        prog: "mrqc benchmark",
        usage: BENCH_USAGE,
        help: BENCH_HELP,
        opts: &BENCH_OPTS,
        positional: Some(PosSpec {
            name: "bench",
            default: "",
            choices: Some(&BENCH_CHOICES),
        }),
    }
}

// ---------------------------------------------------------------- entry

pub fn run_main(args: &[String], out: &mut Vec<u8>, err: &mut Vec<u8>) -> i32 {
    let mut stdout = String::new();
    let mut stderr = String::new();
    let rc = dispatch(args, &mut stdout, &mut stderr);
    out.extend_from_slice(stdout.as_bytes());
    err.extend_from_slice(stderr.as_bytes());
    rc
}

fn dispatch(args: &[String], stdout: &mut String, stderr: &mut String) -> i32 {
    if args.is_empty() {
        return root_error(stderr, "the following arguments are required: command");
    }
    let first = &args[0];
    if first == "-h" || first == "--help" {
        stdout.push_str(ROOT_HELP);
        return 0;
    }
    if first == "--version" {
        stdout.push_str(&format!("mrqc {}\n", VERSION));
        return 0;
    }
    if first.starts_with('-') {
        return root_error(stderr, &format!("unrecognized arguments: {}", first));
    }
    let rest = &args[1..];
    match first.as_str() {
        "demo" => {
            match parse_sub(&demo_spec(), rest, stdout, stderr) {
                Ok(_) => cmd_demo(stdout, stderr),
                Err(code) => code,
            }
        }
        "parse" => match parse_sub(&parse_spec(), rest, stdout, stderr) {
            Ok(p) => cmd_parse(p.value("--input").unwrap_or(""), stdout, stderr),
            Err(code) => code,
        },
        "check" => match parse_sub(&check_spec(), rest, stdout, stderr) {
            Ok(p) => cmd_check(p.value("--input").unwrap_or(""), stdout, stderr),
            Err(code) => code,
        },
        "run" => match parse_sub(&run_spec(), rest, stdout, stderr) {
            Ok(p) => cmd_run(
                p.value("--input").unwrap_or(""),
                p.value("--report").unwrap_or(""),
                stdout,
                stderr,
            ),
            Err(code) => code,
        },
        "benchmark" => match parse_sub(&bench_spec(), rest, stdout, stderr) {
            Ok(p) => cmd_benchmark(&p, stdout, stderr),
            Err(code) => code,
        },
        "datagen" => cmd_datagen(rest, stdout, stderr),
        "web" => cmd_web(rest, stdout, stderr),
        other => root_error(
            stderr,
            &format!(
                "argument command: invalid choice: {} (choose from 'demo', 'parse', 'check', 'run', 'benchmark')",
                organ_core::json::py_repr_str(other)
            ),
        ),
    }
}

fn write_json(stdout: &mut String, value: &JsonValue) {
    stdout.push_str(&value.to_python());
    stdout.push('\n');
}

// ---------------------------------------------------------------- demo

fn cmd_demo(stdout: &mut String, stderr: &mut String) -> i32 {
    let card = RecordCard {
        patient: PatientInfo {
            name: Some(FieldValue {
                value: JsonValue::str("模拟患者（合成）"),
                unit: String::new(),
                confidence: 1.0,
                evidence: Vec::new(),
            }),
            department: Some(FieldValue {
                value: JsonValue::str("普通外科"),
                unit: String::new(),
                confidence: 1.0,
                evidence: Vec::new(),
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let engine = match RuleEngine::builtin() {
        Ok(e) => e,
        Err(e) => {
            stderr.push_str(&format!("[错误] 规则库加载失败：{}\n", e.message));
            return 1;
        }
    };
    let rules_len = engine.rules.len();
    let mut pipe = Pipeline::new("demo");
    let card_for_parse = card.clone();
    let _ = pipe.add_node(
        "解析",
        Box::new(move |ctx: &mut Ctx| {
            ctx.card = Some(card_for_parse.clone());
            Ok(())
        }),
    );
    let card_for_check = card.clone();
    let _ = pipe.add_node(
        "质控",
        Box::new(move |ctx: &mut Ctx| {
            let findings = engine.check(&card_for_check, &PartTexts::new());
            ctx.findings = findings;
            Ok(())
        }),
    );
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    if pipe.success != Some(true) {
        let errs: Vec<String> = pipe
            .results
            .iter()
            .filter(|r| !r.ok)
            .map(|r| r.error.clone())
            .collect();
        stderr.push_str(&format!("[错误] 流水线失败：{}\n", errs.join(", ")));
        return 1;
    }
    let findings_len = ctx.findings.len();
    let ks = knowledge_status();
    let _ = llm_available();
    stdout.push_str(&format!(
        "mrqc {} —— 出院病历内涵质控智能审核系统（骨架自检）\n\n架构状态：\n",
        VERSION
    ));
    stdout.push_str("  [ok] 病历参数卡 schema（统一中间表示，M0 契约）\n");
    stdout.push_str("  [ok] 规则引擎（type 分派 + only_if 门控；无依据规则拒绝加载）\n");
    stdout.push_str("  [ok] 流水线编排（节点注册/耗时记录/失败即停）\n");
    stdout.push_str(&format!(
        "  [ok] 解析器注册表：已注册 {} 个部件解析器（规则优先，证据逐字摘录）\n",
        registered_parts().len()
    ));
    stdout.push_str(&format!(
        "  [ok] 知识库三层：raw={} 份 / blocks={} 块 / rules={} 条（7 类 check_type 全注册）\n",
        ks.raw, ks.blocks, ks.rules
    ));
    stdout.push_str(&format!(
        "  [ok] LLM 兜底（低置信字段补抽 + 防幻觉回验）：{}\n",
        if llm_available() {
            "已配置"
        } else {
            "未配置（自动走纯规则通路）"
        }
    ));
    stdout.push_str(&format!(
        "  [ok] 报告导出（mrqc run --report → docx：签署栏/免责声明/分级统计/依据关联）：{}\n",
        if docx_available() {
            "可用"
        } else {
            "缺 report 组件（cargo build --features report）"
        }
    ));
    stdout.push_str(&format!(
        "  [ok] Web 面板（mrqc web，内联单页 0 外链断网可演示）：{}\n\n",
        if web_available() {
            "可用"
        } else {
            "缺 web 组件（cargo build --features web）"
        }
    ));
    stdout.push_str(&format!(
        "演示运行：解析 → 质控（{} 条规则 → {} 条结论），流水线节点耗时：\n",
        rules_len, findings_len
    ));
    for (name, secs) in &ctx.timings {
        stdout.push_str(&format!("  {:<4} {:.4}s\n", name, secs));
    }
    stdout.push('\n');
    stdout.push_str("路线图：\n");
    stdout.push_str("  M1 数据先行  病种模板 + 合成生成器（真值/植入缺陷） + 规范原文入库\n");
    stdout.push_str("  M2 解析层  六部件解析器 → 病历参数卡，解析 F1 基准\n");
    stdout.push_str("  M3 知识与规则  三层知识库 + 双通道规则引擎（依据关联/门控）\n");
    stdout.push_str("  M4 LLM 兜底  防幻觉兜底抽取/复核 + 基准达标（F1≥0.95、误报 0）\n");
    stdout.push_str("  M5 编排与交付  CLI 端到端 + docx 报告 + Web 面板（0 外链）\n");
    stdout.push_str("  M6 发布  脱敏审计 + 干净环境验证 + GitHub 发布\n\n");
    stdout.push_str("免责声明：本系统只做病历书写质量与记录一致性质控，不是临床决策支持工具；\n");
    stdout.push_str("演示数据全部为合成数据，不构成诊疗依据。\n");
    0
}

// ---------------------------------------------------------------- parse / check / run

fn cmd_parse(input: &str, stdout: &mut String, stderr: &mut String) -> i32 {
    let card = parse_record_dir(input);
    write_json(stdout, &card.to_json());
    if !card.parse_warnings.is_empty() {
        stderr.push_str(&format!(
            "[提示] {} 条解析告警（详见 parse_warnings）\n",
            card.parse_warnings.len()
        ));
    }
    0
}

fn load_engine_strict(stderr: &mut String) -> Option<RuleEngine> {
    match RuleEngine::builtin() {
        Ok(engine) if !engine.rules.is_empty() => Some(engine),
        Ok(_) => {
            stderr.push_str("[错误] 规则库为空：内置知识库\n");
            stderr.push_str(
                "[错误] 知识库缺失（未随包分发或目录被删）——不产出「通过」结论，退出码 2\n",
            );
            None
        }
        Err(e) => {
            stderr.push_str(&format!("[错误] 规则库加载失败：{}\n", e.message));
            None
        }
    }
}

fn cmd_check(input: &str, stdout: &mut String, stderr: &mut String) -> i32 {
    let engine = match load_engine_strict(stderr) {
        Some(e) => e,
        None => return 2,
    };
    let (part_texts, warnings) = load_part_texts(input);
    let mut card = parse_texts(&part_texts);
    card.parse_warnings.splice(0..0, warnings);
    let notes = run_llm_fallback(&mut card, &part_texts);
    for n in notes {
        stderr.push_str(&n);
        stderr.push('\n');
    }
    let findings = engine.check(&card, &part_texts);
    let arr: Vec<JsonValue> = findings.iter().map(|f| f.to_json()).collect();
    write_json(stdout, &JsonValue::Array(arr));
    let non_pass: Vec<_> = findings.iter().filter(|f| f.status != "pass").collect();
    let n_fail = non_pass.iter().filter(|f| f.status == "fail").count();
    let n_need = non_pass
        .iter()
        .filter(|f| f.status == "need_confirm")
        .count();
    stderr.push_str(&format!(
        "[结论] 共 {} 条规则参评：{} 条结论非 pass（fail={} / need_confirm={}）\n",
        engine.rules.len(),
        non_pass.len(),
        n_fail,
        n_need
    ));
    0
}

fn cmd_run(input: &str, report: &str, stdout: &mut String, stderr: &mut String) -> i32 {
    if !report.is_empty() && !docx_available() {
        stderr.push_str("[缺依赖] --report 需要 report 组件：cargo build --features report\n");
        return 2;
    }
    if load_engine_strict(stderr).is_none() {
        return 2;
    }
    let mut pipe = match build_pipeline(input, report, true) {
        Ok(p) => p,
        Err(e) => {
            stderr.push_str(&format!("[错误] 流水线失败：{}\n", e.message));
            return 1;
        }
    };
    let mut ctx = Ctx::default();
    pipe.run(&mut ctx);
    for n in &ctx.notes {
        stderr.push_str(n);
        stderr.push('\n');
    }
    if pipe.success != Some(true) {
        let errs: Vec<String> = pipe
            .results
            .iter()
            .filter(|r| !r.ok)
            .map(|r| r.error.clone())
            .collect();
        stderr.push_str(&format!("[错误] 流水线失败：{}\n", errs.join("；")));
        return 1;
    }
    let card = ctx.card.clone().unwrap_or_default();
    let result = JsonValue::obj(vec![
        ("record_id", JsonValue::str(py_path_name(input))),
        ("patient", card.patient.to_json()),
        (
            "findings",
            JsonValue::Array(ctx.findings.iter().map(|f| f.to_json()).collect()),
        ),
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
    ]);
    write_json(stdout, &result);
    let summary = ctx.summary.clone().unwrap_or(JsonValue::Null);
    let n_rules = match summary.get("n_rules") {
        Some(JsonValue::Int(i)) => *i,
        _ => 0,
    };
    let gi = |k: &str| -> i64 {
        match summary.get(k) {
            Some(JsonValue::Int(i)) => *i,
            _ => 0,
        }
    };
    stderr.push_str(&format!(
        "[汇总] 总体结论：{} ｜ 参评规则 {} 条：通过 {} / 不通过 {} / 待人工确认 {}\n",
        match summary.get("overall_label") {
            Some(v) => pystr(v),
            None => String::new(),
        },
        n_rules,
        gi("n_pass"),
        gi("n_fail"),
        gi("n_need_confirm")
    ));
    let timing_text: Vec<String> = ctx
        .timings
        .iter()
        .map(|(k, v)| format!("{} {:.3}s", k, v))
        .collect();
    stderr.push_str(&format!("[耗时] {}\n", timing_text.join("  ")));
    if !report.is_empty() {
        stderr.push_str(&format!("[报告] 已导出 docx：{}\n", report));
    }
    0
}

// ---------------------------------------------------------------- benchmark

fn cmd_benchmark(p: &Parsed, stdout: &mut String, stderr: &mut String) -> i32 {
    let bench = p.positional.clone().unwrap_or_default();
    let data = p.value("--data").unwrap_or("").to_string();
    let min_f1: f64 = p
        .value("--min-f1")
        .unwrap_or("0.95")
        .parse()
        .unwrap_or(0.95);
    let min_rate: f64 = p
        .value("--min-detection-rate")
        .unwrap_or("0.95")
        .parse()
        .unwrap_or(0.95);
    if bench == "parse" {
        let data_dir = if data.is_empty() {
            "data/samples".to_string()
        } else {
            data
        };
        if !std::path::Path::new(&data_dir).is_dir() {
            stderr.push_str(&format!(
                "[错误] 数据集目录不存在：{}\n",
                py_path_str(&data_dir)
            ));
            return 2;
        }
        let r = match evaluate_dataset(&data_dir) {
            Ok(r) => r,
            Err(e) => {
                stderr.push_str(&format!("[错误] {}\n", e.message));
                return 2;
            }
        };
        write_json(stdout, &r);
        let violations = r
            .get("records_with_evidence_violations")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if violations != 0 {
            return 1;
        }
        let f1 = r.get("f1").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if f1 < min_f1 {
            stderr.push_str(&format!(
                "[未达标] F1 {} < 门槛 {}\n",
                py_format_fixed(f1, 4),
                py_format_fixed(min_f1, 4)
            ));
            return 1;
        }
        return 0;
    }
    if bench == "detect" {
        let data_dir = if data.is_empty() {
            "data/paired".to_string()
        } else {
            data
        };
        if !std::path::Path::new(&data_dir).is_dir() {
            stderr.push_str(&format!(
                "[错误] 数据集目录不存在：{}\n",
                py_path_str(&data_dir)
            ));
            return 2;
        }
        let r = match evaluate_detect(&data_dir) {
            Ok(r) => r,
            Err(e) => {
                stderr.push_str(&format!("[错误] {}\n", e.message));
                return 2;
            }
        };
        write_json(stdout, &strip_details(&r));
        let clean_fp = r
            .get("clean_false_positives")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let unexpected = r
            .get("unexpected_findings")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let rate = r
            .get("detection_rate")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if clean_fp > 0 || unexpected > 0 || rate < min_rate {
            stderr.push_str(&format!(
                "[未达标] 门槛：干净误报 0 + 非预期结论 0 + 检出率 ≥ {}\n",
                py_format_fixed(min_rate, 2)
            ));
            return 1;
        }
        return 0;
    }
    stderr.push_str(
        "[未实现] 基准名可选 parse（解析 F1）/ detect（端到端检出，M4 已实现）；空名无默认基准\n",
    );
    2
}

// ---------------------------------------------------------------- datagen (Rust extension)

fn datagen_parse_error(stderr: &mut String, msg: &str) -> i32 {
    stderr.push_str(DATAGEN_USAGE);
    stderr.push('\n');
    stderr.push_str(&format!("mrqc datagen: error: {}\n", msg));
    2
}

fn cmd_datagen(args: &[String], stdout: &mut String, stderr: &mut String) -> i32 {
    let mut out: Option<String> = None;
    let mut count: i64 = 60;
    let mut seed: i64 = 20261003;
    let mut paired = false;
    let mut per_defect: i64 = 3;
    let mut clean_controls: i64 = 12;
    let mut verify: Option<Vec<String>> = None;
    let mut i = 0usize;
    while i < args.len() {
        let tok = &args[i];
        if tok == "-h" || tok == "--help" {
            stdout.push_str(DATAGEN_HELP);
            return 0;
        }
        if tok == "--paired" {
            paired = true;
            i += 1;
            continue;
        }
        let (name, inline) = match tok.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (tok.clone(), None),
        };
        let mut take = |need_val: bool| -> Result<Option<String>, i32> {
            if let Some(v) = inline.clone() {
                return Ok(Some(v));
            }
            if need_val {
                match args.get(i + 1) {
                    Some(v) if looks_like_option_value(v) => {
                        i += 1;
                        Ok(Some(v.clone()))
                    }
                    _ => Err(datagen_parse_error(
                        stderr,
                        &format!("argument {}: expected one argument", name),
                    )),
                }
            } else {
                Ok(None)
            }
        };
        match name.as_str() {
            "--out" => match take(true) {
                Ok(v) => out = v,
                Err(c) => return c,
            },
            "--count" => match take(true) {
                Ok(Some(v)) => match v.trim().parse::<i64>() {
                    Ok(n) => count = n,
                    Err(_) => {
                        return datagen_parse_error(
                            stderr,
                            &format!(
                                "argument --count: invalid int value: {}",
                                organ_core::json::py_repr_str(&v)
                            ),
                        )
                    }
                },
                _ => unreachable!(),
            },
            "--seed" => match take(true) {
                Ok(Some(v)) => match v.trim().parse::<i64>() {
                    Ok(n) => seed = n,
                    Err(_) => {
                        return datagen_parse_error(
                            stderr,
                            &format!(
                                "argument --seed: invalid int value: {}",
                                organ_core::json::py_repr_str(&v)
                            ),
                        )
                    }
                },
                _ => unreachable!(),
            },
            "--per-defect" => match take(true) {
                Ok(Some(v)) => match v.trim().parse::<i64>() {
                    Ok(n) => per_defect = n,
                    Err(_) => {
                        return datagen_parse_error(
                            stderr,
                            &format!(
                                "argument --per-defect: invalid int value: {}",
                                organ_core::json::py_repr_str(&v)
                            ),
                        )
                    }
                },
                _ => unreachable!(),
            },
            "--clean-controls" => match take(true) {
                Ok(Some(v)) => match v.trim().parse::<i64>() {
                    Ok(n) => clean_controls = n,
                    Err(_) => {
                        return datagen_parse_error(
                            stderr,
                            &format!(
                                "argument --clean-controls: invalid int value: {}",
                                organ_core::json::py_repr_str(&v)
                            ),
                        )
                    }
                },
                _ => unreachable!(),
            },
            "--verify" => {
                let mut dirs: Vec<String> = Vec::new();
                if let Some(v) = inline {
                    dirs.push(v);
                } else {
                    let mut j = i + 1;
                    while j < args.len() && !args[j].starts_with('-') {
                        dirs.push(args[j].clone());
                        j += 1;
                    }
                    i = j.saturating_sub(1);
                }
                verify = Some(dirs);
            }
            _ => return datagen_parse_error(stderr, &format!("unrecognized arguments: {}", tok)),
        }
        i += 1;
    }
    if let Some(dirs) = verify {
        let mut rc = 0;
        for target in dirs {
            match verify_dataset(&target) {
                Ok(result) => {
                    stdout.push_str(&format!("对账：{}\n", result.dataset));
                    stdout.push_str(&format!(
                        "  记录 {} 份（干净对照 {} 份）\n",
                        result.records, result.clean
                    ));
                    let covered: Vec<String> = result
                        .defect_counts
                        .iter()
                        .map(|(k, v)| format!("{}×{}", k, v))
                        .collect();
                    stdout.push_str(&format!(
                        "  缺陷覆盖：{}\n",
                        if covered.is_empty() {
                            "（无 defects.json）".to_string()
                        } else {
                            covered.join(", ")
                        }
                    ));
                    if result.problems.is_empty() {
                        stdout.push_str(
                            "  [通过] 往返一致、证据子串、日期与天数、缺陷 ID 全部对账通过\n",
                        );
                    } else {
                        rc = 1;
                        stdout.push_str(&format!("  [失败] {} 个问题：\n", result.problems.len()));
                        for p in result.problems.iter().take(50) {
                            stdout.push_str(&format!("    - {}\n", p));
                        }
                        if result.problems.len() > 50 {
                            stdout.push_str(&format!(
                                "    ...（其余 {} 条省略）\n",
                                result.problems.len() - 50
                            ));
                        }
                    }
                }
                Err(e) => {
                    stderr.push_str(&format!("[错误] {}\n", e.message));
                    rc = 1;
                }
            }
        }
        return rc;
    }
    let out_dir = match out {
        Some(o) if !o.is_empty() => o,
        _ => {
            stdout.push_str(DATAGEN_HELP);
            return 2;
        }
    };
    if paired {
        match generate_paired(&out_dir, per_defect, clean_controls, seed) {
            Ok(summary) => {
                stdout.push_str(&format!("配对集生成完成：{}\n", summary.out));
                stdout.push_str(&format!(
                    "  缺陷注入：{} 类 × {} 份（ID 表见 plan/04 §7）\n",
                    summary.defect_records.len(),
                    summary.per_defect
                ));
                stdout.push_str(&format!("  干净对照：{} 份\n", summary.clean_controls));
                for did in mrqc_core::datagen::inject::INJECTION_ORDER {
                    let n = summary
                        .defect_records
                        .iter()
                        .find(|(k, _)| k == did)
                        .map(|(_, v)| *v)
                        .unwrap_or(0);
                    stdout.push_str(&format!("    {:<10} {} 份\n", did, n));
                }
            }
            Err(e) => {
                stderr.push_str(&format!("[错误] {}\n", e.message));
                return 1;
            }
        }
    } else {
        match generate_clean(&out_dir, count, seed) {
            Ok(summary) => {
                stdout.push_str(&format!("干净集生成完成：{}\n", summary.out));
                stdout.push_str(&format!(
                    "  共 {} 份（seed={}）\n",
                    summary.count, summary.seed
                ));
                let mut per = summary.per_disease.clone();
                per.sort_by(|a, b| a.0.cmp(&b.0));
                for (tid, n) in per {
                    stdout.push_str(&format!("    {:<12} {} 份\n", tid, n));
                }
            }
            Err(e) => {
                stderr.push_str(&format!("[错误] {}\n", e.message));
                return 1;
            }
        }
    }
    stdout.push_str("位级复现校验：同 seed 重跑本命令，git status 应零变化。\n");
    0
}

// ---------------------------------------------------------------- web (Rust extension)

fn cmd_web(args: &[String], stdout: &mut String, stderr: &mut String) -> i32 {
    let mut host = "127.0.0.1".to_string();
    let mut port: u16 = 8000;
    let mut i = 0usize;
    while i < args.len() {
        let tok = &args[i];
        if tok == "-h" || tok == "--help" {
            stdout.push_str(WEB_HELP);
            return 0;
        }
        let (name, inline) = match tok.split_once('=') {
            Some((n, v)) => (n.to_string(), Some(v.to_string())),
            None => (tok.clone(), None),
        };
        let next_val = match inline {
            Some(v) => Some(v),
            None => match args.get(i + 1) {
                Some(v) if looks_like_option_value(v) => {
                    i += 1;
                    Some(v.clone())
                }
                _ => None,
            },
        };
        match name.as_str() {
            "--host" => match next_val {
                Some(v) => host = v,
                None => {
                    stderr.push_str(WEB_USAGE);
                    stderr.push_str("\nmrqc web: error: argument --host: expected one argument\n");
                    return 2;
                }
            },
            "--port" => match next_val {
                Some(v) => match v.trim().parse::<u16>() {
                    Ok(p) => port = p,
                    Err(_) => {
                        stderr.push_str(WEB_USAGE);
                        stderr.push_str(&format!(
                            "\nmrqc web: error: argument --port: invalid int value: {}\n",
                            organ_core::json::py_repr_str(&v)
                        ));
                        return 2;
                    }
                },
                None => {
                    stderr.push_str(WEB_USAGE);
                    stderr.push_str("\nmrqc web: error: argument --port: expected one argument\n");
                    return 2;
                }
            },
            _ => {
                stderr.push_str(WEB_USAGE);
                stderr.push_str(&format!(
                    "\nmrqc web: error: unrecognized arguments: {}\n",
                    tok
                ));
                return 2;
            }
        }
        i += 1;
    }
    if !web_available() {
        stderr.push_str("[缺依赖] Web 面板需要 web 组件：请重新构建启用 --features web\n");
        return 2;
    }
    match mrqc_core::web::serve(&host, port) {
        Ok(()) => 0,
        Err(msg) => {
            stderr.push_str(&format!("[错误] {}\n", msg));
            1
        }
    }
}

#[allow(dead_code)]
fn _unused_helpers() {
    let _ = summarize;
    let _ = LlmError("x".to_string());
    let _ = web_logic::web_available();
}
