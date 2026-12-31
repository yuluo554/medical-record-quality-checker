# -*- coding: utf-8 -*-
"""mrqc benchmark harness: cold CLI / in-process / pure compute, legacy vs Rust.

Three separate measurement scopes (never mixed):
  * cold    - fresh subprocess per invocation (includes interpreter/binary spawn)
  * inproc  - same-process API/CLI call (legacy Python vs Rust library+inproc CLI)
  * pure    - preloaded card/engine compute only (no IO, no JSON/report output)

Usage:
  python harness/bench_harness.py --legacy ../legacy --rust target/release/mrqc.exe \
      --json bench/results/bench.json --md bench/results/bench.md
"""
import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

INPROC_KEYS = [
    "benchmark_parse_ms",
    "run_one_sample_ms",
    "benchmark_parse_cli_ms",
    "benchmark_detect_cli_ms",
    "detect_eval_ms",
    "rule_engine_ms",
    "parse_one_ms",
    "parse_texts_ms",
    "parse_all_texts_ms",
]
PURE_KEYS = ["rule_engine_ms", "parse_one_ms", "parse_texts_ms", "parse_all_texts_ms"]
COLD_KEYS = ["demo", "benchmark_parse", "benchmark_detect"]


def stats(ts):
    ts = sorted(ts)
    n = len(ts)
    median = statistics.median(ts)
    p90 = ts[min(n - 1, max(0, int(-(-n * 0.9 // 1)) - 1))]
    return {"n": n, "median_ms": round(median, 3), "min_ms": round(ts[0], 3), "p90_ms": round(p90, 3)}


def measure_cold(cmd, cwd, n, env=None):
    subprocess.run(cmd, cwd=str(cwd), env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
    ts = []
    for _ in range(n):
        t0 = time.perf_counter()
        subprocess.run(cmd, cwd=str(cwd), env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
        ts.append((time.perf_counter() - t0) * 1000.0)
    return stats(ts)


def load_floor(baselines: str):
    if not baselines:
        return None
    p = Path(baselines) / "spawn_floors.json"
    if not p.is_file():
        return None
    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except Exception:
        return None
    return data


def main(argv=None):
    ap = argparse.ArgumentParser(description="mrqc bench harness (cold / inproc / pure)")
    ap.add_argument("--legacy", default=os.environ.get("LEGACY_REPO", str(ROOT.parent / "legacy")))
    ap.add_argument("--rust", default=os.environ.get("MRQC_RUST", str(ROOT / "target" / "release" / ("mrqc.exe" if os.name == "nt" else "mrqc"))))
    ap.add_argument("--inproc-exe", default=str(ROOT / "target" / "release" / "examples" / ("inproc_bench.exe" if os.name == "nt" else "inproc_bench")))
    ap.add_argument("--baselines", default="")
    ap.add_argument("--cold-n", type=int, default=7)
    ap.add_argument("--parse-n", type=int, default=5)
    ap.add_argument("--run-n", type=int, default=10)
    ap.add_argument("--rounds", type=int, default=3, help="repeat each measurement block; report median-of-round-medians")
    ap.add_argument("--json", default="")
    ap.add_argument("--md", default="")
    args = ap.parse_args(argv)

    legacy = Path(args.legacy).resolve()
    rust = Path(args.rust).resolve()
    inproc_exe = Path(args.inproc_exe).resolve()
    env = dict(os.environ)
    env["PYTHONPATH"] = str(legacy / "src")
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    for k in ("MRQC_LLM_BASE_URL", "MRQC_LLM_API_KEY", "MRQC_LLM_MODEL"):
        env.pop(k, None)
    cwd = ROOT

    def aggregate(rounds_list):
        med = statistics.median([r["median_ms"] for r in rounds_list])
        mins = min(r["min_ms"] for r in rounds_list)
        p90 = statistics.median([r["p90_ms"] for r in rounds_list])
        return {"n": sum(r["n"] for r in rounds_list), "median_ms": round(med, 3), "min_ms": round(mins, 3), "p90_ms": round(p90, 3),
                "rounds": [[round(r["median_ms"], 3) for r in rounds_list]]}

    def agg_simple(rounds_list):
        med = statistics.median([r["median_ms"] for r in rounds_list])
        mins = min(r["min_ms"] for r in rounds_list)
        p90 = statistics.median([r["p90_ms"] for r in rounds_list])
        return {"n": sum(r["n"] for r in rounds_list), "median_ms": round(med, 3), "min_ms": round(mins, 3), "p90_ms": round(p90, 3),
                "round_medians_ms": [round(r["median_ms"], 3) for r in rounds_list]}

    rounds = max(1, args.rounds)
    result = {"cold": {}, "inproc": {}, "pure": {}, "meta": {}}
    # ---------------- cold ----------------
    cold_cmds_py = {
        "demo": [sys.executable, "-X", "utf8", "-m", "mrqc.cli", "demo"],
        "benchmark_parse": [sys.executable, "-X", "utf8", "-m", "mrqc.cli", "benchmark", "parse"],
        "benchmark_detect": [sys.executable, "-X", "utf8", "-m", "mrqc.cli", "benchmark", "detect"],
    }
    cold_args = {
        "demo": ["demo"],
        "benchmark_parse": ["benchmark", "parse"],
        "benchmark_detect": ["benchmark", "detect"],
    }
    for key in COLD_KEYS:
        py = agg_simple([measure_cold(cold_cmds_py[key], cwd, args.cold_n, env) for _ in range(rounds)])
        rs = agg_simple([measure_cold([str(rust), *cold_args[key]], cwd, args.cold_n) for _ in range(rounds)])
        result["cold"][key] = {"legacy": py, "rust": rs, "speedup": round(py["median_ms"] / rs["median_ms"], 2) if rs["median_ms"] else None}

    # ---------------- inproc ----------------
    py_rounds = []
    rs_rounds = []
    for _ in range(rounds):
        p = subprocess.run([sys.executable, str(ROOT / "harness" / "py_inproc_driver.py"), str(args.parse_n), str(args.run_n)],
                           cwd=str(cwd), env=env, capture_output=True, text=True, encoding="utf-8")
        if p.returncode != 0:
            print("python inproc driver failed:\n" + p.stderr[-2000:], file=sys.stderr)
            return 2
        py_rounds.append(json.loads(p.stdout.strip().splitlines()[-1]))
        p = subprocess.run([str(inproc_exe), str(args.parse_n), str(args.run_n)], cwd=str(cwd), capture_output=True, text=True, encoding="utf-8")
        if p.returncode != 0:
            print("rust inproc bench failed:\n" + p.stderr[-2000:], file=sys.stderr)
            return 2
        rs_rounds.append(json.loads(p.stdout.strip().splitlines()[-1]))
    for key in INPROC_KEYS:
        py_v = agg_simple([r[key] for r in py_rounds])
        rs_v = agg_simple([r[key] for r in rs_rounds])
        bucket = "pure" if key in PURE_KEYS else "inproc"
        result[bucket][key] = {
            "legacy": py_v, "rust": rs_v,
            "speedup": round(py_v["median_ms"] / rs_v["median_ms"], 2) if rs_v["median_ms"] else None,
        }

    floors = load_floor(args.baselines)
    result["meta"] = {
        "legacy": str(legacy),
        "rust": str(rust),
        "inproc_exe": str(inproc_exe),
        "cold_n": args.cold_n,
        "rounds": rounds,
        "parse_n": args.parse_n,
        "run_n": args.run_n,
        "timestamp_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "notes": [
            "cold includes process spawn; Windows spawn floor ~10-19 ms (see plan baselines/spawn_floors.json), so cold speedup is capped ~8-15x",
            "inproc compares legacy Python API/CLI-in-process vs Rust library/in-process CLI; pure is preloaded compute only",
            "no claim of 100x: observed speedups are reported as measured, target band for 60-record parse is 15-40x",
        ],
        "spawn_floors": floors.get("rust_binary_ms") if isinstance(floors, dict) else floors,
    }

    if args.json:
        Path(args.json).parent.mkdir(parents=True, exist_ok=True)
        Path(args.json).write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")

    labels = {
        "demo": "冷启动 demo",
        "benchmark_parse": "冷启动 benchmark parse（60 份）",
        "benchmark_detect": "冷启动 benchmark detect（54 份）",
        "benchmark_parse_ms": "inproc benchmark parse（60 份解析+对账）",
        "run_one_sample_ms": "inproc 单份 run（解析→质控→汇总，含输出）",
        "benchmark_parse_cli_ms": "inproc CLI benchmark parse",
        "benchmark_detect_cli_ms": "inproc CLI benchmark detect（54 份）",
        "detect_eval_ms": "inproc detect eval（54 份）",
        "rule_engine_ms": "pure 规则引擎 check（单份卡片，33 条规则）",
        "parse_one_ms": "pure 单份六部件解析（含读盘）",
        "parse_texts_ms": "pure 单份六部件解析（预载文本，零 IO）",
        "parse_all_texts_ms": "pure 60 份六部件解析（预载文本，零 IO）",
    }
    md = ["# mrqc 基准（legacy Python v0.2.0 vs Rust rewrite）", "",
          "- 机器口径：同一台 Windows 机器，输入冻结在 `data/`（60 samples / 54 paired），无 LLM 网络调用。",
          "- 口径拆分：`cold` = 子进程冷启动（含 spawn 地板）；`inproc` = 进程内调用；`pure` = 预载卡片/引擎的纯计算。",
          "- 冷启动受 Windows 进程创建地板（约 10–19 ms）封顶，上限约 8–15×；不虚报 100×。", "",
          "| 口径 | 指标 | legacy 中位 ms | Rust 中位 ms | 倍数 |", "|---|---|---:|---:|---:|"]
    for bucket, title in (("cold", "cold"), ("inproc", "inproc"), ("pure", "pure")):
        for key, row in result[bucket].items():
            md.append("| %s | %s | %.3f | %.3f | %.1f× |" % (
                title, labels.get(key, key), row["legacy"]["median_ms"], row["rust"]["median_ms"], row["speedup"] or 0.0))
    md += ["", "说明：", ""]
    for n in result["meta"]["notes"]:
        md.append("- " + n)
    md.append("")
    if args.md:
        Path(args.md).parent.mkdir(parents=True, exist_ok=True)
        Path(args.md).write_text("\n".join(md), encoding="utf-8")
    print("\n".join(md))
    return 0


if __name__ == "__main__":
    sys.exit(main())
