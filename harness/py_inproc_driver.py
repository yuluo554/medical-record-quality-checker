# -*- coding: utf-8 -*-
"""Legacy Python in-process benchmark driver (cwd = repo root with data/).

Requires PYTHONPATH=<legacy>/src. Emits one JSON object with per-mode
{n, median_ms, min_ms, p90_ms}. Mirrors crates/mrqc-cli/examples/inproc_bench.rs.
"""
import contextlib
import io
import json
import os
import statistics
import sys
import time
from pathlib import Path

devnull = open(os.devnull, "w", encoding="utf-8")

from mrqc.cli import main as mrqc_main  # noqa: E402
from mrqc.eval.parse_f1 import evaluate_dataset  # noqa: E402
from mrqc.eval.detect import evaluate_dataset as evaluate_detect  # noqa: E402
from mrqc.knowledge import knowledge_dir  # noqa: E402
from mrqc.parsers import load_part_texts, parse_record_dir, parse_texts  # noqa: E402

from mrqc.rules import RuleEngine  # noqa: E402


def measure(fn, n):
    fn()
    ts = []
    for _ in range(n):
        t0 = time.perf_counter()
        fn()
        ts.append((time.perf_counter() - t0) * 1000.0)
    ts.sort()
    median = statistics.median(ts)
    p90 = ts[min(len(ts) - 1, max(0, int(-(-len(ts) * 0.9 // 1)) - 1))]
    return {"n": n, "median_ms": round(median, 4), "min_ms": round(ts[0], 4), "p90_ms": round(p90, 4)}


def run_cli(args):
    with contextlib.redirect_stdout(devnull), contextlib.redirect_stderr(devnull):
        return mrqc_main(args)


parse_n = int(sys.argv[1]) if len(sys.argv) > 1 else 5
run_n = int(sys.argv[2]) if len(sys.argv) > 2 else 10

out = {}
out["benchmark_parse_ms"] = measure(lambda: evaluate_dataset("data/samples"), parse_n)
out["run_one_sample_ms"] = measure(lambda: run_cli(["run", "--input", "data/samples/appendicitis_001"]), run_n)
out["benchmark_parse_cli_ms"] = measure(lambda: run_cli(["benchmark", "parse"]), parse_n)
out["benchmark_detect_cli_ms"] = measure(lambda: run_cli(["benchmark", "detect"]), parse_n)
out["detect_eval_ms"] = measure(lambda: evaluate_detect(Path("data/paired")), parse_n)

# pure compute: preloaded engine/card, no file IO, no report/JSON output
engine = RuleEngine.load(knowledge_dir() / "rules")
texts, _warnings = load_part_texts("data/samples/appendicitis_001")
card = parse_texts(texts)
out["rule_engine_ms"] = measure(lambda: engine.check(card, part_texts=texts), 100)
out["parse_one_ms"] = measure(lambda: parse_record_dir("data/samples/appendicitis_001"), 50)
out["parse_texts_ms"] = measure(lambda: parse_texts(texts), 100)
_all_dirs = sorted(p for p in Path("data/samples").iterdir() if p.is_dir())
_all_parts = [load_part_texts(d)[0] for d in _all_dirs]
out["parse_all_texts_ms"] = measure(lambda: [parse_texts(pt) for pt in _all_parts], 5)
print(json.dumps(out, ensure_ascii=False))
