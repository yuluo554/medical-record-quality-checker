//! In-process benchmark driver for Rust mrqc (run from repo root).
//! Outputs one JSON object: per-mode {n, median_ms, min_ms, p90_ms}.

use std::time::Instant;

use mrqc_core::eval::{evaluate_dataset, evaluate_detect};

fn stats(mut ts: Vec<f64>) -> (f64, f64, f64) {
    ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = ts.len();
    let median = if n % 2 == 1 {
        ts[n / 2]
    } else {
        (ts[n / 2 - 1] + ts[n / 2]) / 2.0
    };
    let p90 = ts[((n as f64 * 0.9).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1)];
    (median, ts[0], p90)
}

fn measure<F: FnMut()>(n: usize, mut f: F) -> (f64, f64, f64, usize) {
    f(); // warmup
    let mut ts = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        f();
        ts.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (median, min, p90) = stats(ts);
    (median, min, p90, n)
}

fn metric(v: (f64, f64, f64, usize)) -> organ_core::json::JsonValue {
    organ_core::json::JsonValue::obj(vec![
        ("n", organ_core::json::JsonValue::Int(v.3 as i64)),
        ("median_ms", organ_core::json::JsonValue::Float(v.0)),
        ("min_ms", organ_core::json::JsonValue::Float(v.1)),
        ("p90_ms", organ_core::json::JsonValue::Float(v.2)),
    ])
}

fn main() {
    use mrqc_core::parsers::{load_part_texts, parse_record_dir};
    use mrqc_core::rules::RuleEngine;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let parse_n: usize = args.first().and_then(|s| s.parse().ok()).unwrap_or(5);
    let run_n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);

    let benchmark_parse = measure(parse_n, || {
        let _ = evaluate_dataset("data/samples").expect("data/samples");
    });
    let run_one_sample = measure(run_n, || {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let _ = mrqc_cli::run_main(
            &[
                "run".to_string(),
                "--input".to_string(),
                "data/samples/appendicitis_001".to_string(),
            ],
            &mut out,
            &mut err,
        );
    });
    let benchmark_parse_cli = measure(parse_n, || {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let _ = mrqc_cli::run_main(
            &["benchmark".to_string(), "parse".to_string()],
            &mut out,
            &mut err,
        );
    });
    let benchmark_detect_cli = measure(parse_n, || {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let _ = mrqc_cli::run_main(
            &["benchmark".to_string(), "detect".to_string()],
            &mut out,
            &mut err,
        );
    });
    let detect_eval = measure(parse_n, || {
        let _ = evaluate_detect("data/paired").expect("data/paired");
    });

    // pure compute: preloaded engine/card, no file IO, no report/JSON output
    let engine = RuleEngine::builtin().expect("builtin rules");
    let (_texts, _) = load_part_texts("data/samples/appendicitis_001");
    let card = parse_record_dir("data/samples/appendicitis_001");
    let texts = _texts;
    let rule_engine = measure(100, || {
        let _ = engine.check(&card, &texts);
    });
    let parse_one = measure(50, || {
        let _ = parse_record_dir("data/samples/appendicitis_001");
    });
    let parse_texts_one = measure(100, || {
        let _ = mrqc_core::parsers::parse_texts(&texts);
    });
    let mut sample_dirs: Vec<String> = std::fs::read_dir("data/samples")
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.path().to_string_lossy().to_string())
        .collect();
    sample_dirs.sort();
    let all_parts: Vec<mrqc_core::parsers::PartTexts> =
        sample_dirs.iter().map(|d| load_part_texts(d).0).collect();
    let parse_all_texts = measure(5, || {
        for pt in &all_parts {
            let _ = mrqc_core::parsers::parse_texts(pt);
        }
    });

    let payload = organ_core::json::JsonValue::obj(vec![
        ("benchmark_parse_ms", metric(benchmark_parse)),
        ("run_one_sample_ms", metric(run_one_sample)),
        ("benchmark_parse_cli_ms", metric(benchmark_parse_cli)),
        ("benchmark_detect_cli_ms", metric(benchmark_detect_cli)),
        ("detect_eval_ms", metric(detect_eval)),
        ("rule_engine_ms", metric(rule_engine)),
        ("parse_one_ms", metric(parse_one)),
        ("parse_texts_ms", metric(parse_texts_one)),
        ("parse_all_texts_ms", metric(parse_all_texts)),
    ]);
    println!("{}", payload.to_python_compact());
}
