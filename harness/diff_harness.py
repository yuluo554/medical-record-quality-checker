# -*- coding: utf-8 -*-
"""mrqc differential harness: legacy Python (v0.2.0) vs Rust rewrite.

Compares stdout/stderr bytes + exit codes for the full legacy CLI surface
(argparse contract, parse/check/run over all 60 samples + 54 paired records,
benchmark parse/detect, datagen byte-for-byte tree reproduction, docx report
content / zero-external-link / determinism).

Usage:
  python harness/diff_harness.py --legacy ../legacy --rust target/release/mrqc.exe \
      --json bench/results/diff.json --md bench/results/diff.md
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
W_NS = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


def run_cmd(cmd, cwd, env=None, timeout=120):
    p = subprocess.run(cmd, cwd=str(cwd), env=env, capture_output=True, timeout=timeout)
    return {"rc": p.returncode, "stdout": p.stdout, "stderr": p.stderr}


def py_env(legacy):
    env = dict(os.environ)
    env["PYTHONPATH"] = str(Path(legacy) / "src")
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    for k in ("MRQC_LLM_BASE_URL", "MRQC_LLM_API_KEY", "MRQC_LLM_MODEL"):
        env.pop(k, None)
    return env


def strip_timings_json(data: bytes) -> bytes:
    try:
        obj = json.loads(data.decode("utf-8"))
    except Exception:
        return data
    if isinstance(obj, dict) and isinstance(obj.get("timings"), dict):
        obj["timings"] = {k: 0.0 for k in obj["timings"]}
        return json.dumps(obj, ensure_ascii=False, indent=2).encode("utf-8") + b"\n"
    return data


def norm_run_stderr(data: bytes) -> bytes:
    text = data.decode("utf-8", errors="replace")
    text = re.sub(r"^\[耗时\].*$", "[耗时] <timings>", text, flags=re.M)
    return text.encode("utf-8")


def norm_demo_stdout(data: bytes) -> bytes:
    text = data.decode("utf-8", errors="replace").replace("\r\n", "\n")
    text = re.sub(r"^(  \S+\s+)\d+\.\d{4}s$", r"\1<T>s", text, flags=re.M)
    lines = []
    for ln in text.split("\n"):
        if ln.startswith("  [ok] Web 面板"):
            ln = "  [ok] Web 面板：<capability>"
        lines.append(ln)
    return "\n".join(lines).encode("utf-8")


def norm_report_path(data: bytes, report_arg: str) -> bytes:
    text = data.decode("utf-8", errors="replace")
    text = text.replace(report_arg, "<REPORT>")
    return text.encode("utf-8")


def tree_hash(root: Path):
    out = {}
    for f in sorted(root.rglob("*")):
        if f.is_file():
            out[f.relative_to(root).as_posix()] = hashlib.sha256(f.read_bytes()).hexdigest()
    return out


def docx_structure(path: Path):
    """Extract paragraphs + tables text from word/document.xml (no external deps)."""
    with zipfile.ZipFile(str(path)) as z:
        names = z.namelist()
        xml = z.read("word/document.xml")
        external = []
        for n in names:
            if n.endswith(".rels") and b'TargetMode="External"' in z.read(n):
                external.append(n)
        core = z.read("docProps/core.xml").decode("utf-8") if "docProps/core.xml" in names else ""
        root = ET.fromstring(xml)
        body = root.find(W_NS + "body")
        paragraphs, tables = [], []

        def para_text(p):
            return "".join(t.text or "" for t in p.iter(W_NS + "t"))

        for child in list(body):
            if child.tag == W_NS + "p":
                paragraphs.append(para_text(child))
            elif child.tag == W_NS + "tbl":
                rows = []
                for tr in child.findall(W_NS + "tr"):
                    cells = []
                    for tc in tr.findall(W_NS + "tc"):
                        cells.append("\n".join(para_text(p) for p in tc.findall(W_NS + "p")))
                    rows.append(cells)
                tables.append(rows)
        return {
            "paragraphs": paragraphs,
            "tables": tables,
            "external_rels": external,
            "core_xml": core,
        }


def first_diff(a: bytes, b: bytes):
    n = min(len(a), len(b))
    for i in range(n):
        if a[i] != b[i]:
            return "byte offset %d: legacy=%r rust=%r" % (i, a[max(0, i - 40):i + 60], b[max(0, i - 40):i + 60])
    if len(a) != len(b):
        return "length legacy=%d rust=%d; tail legacy=%r rust=%r" % (len(a), len(b), a[n:n + 80], b[n:n + 80])
    return ""


class Harness:
    def __init__(self, legacy: Path, rust: Path, cwd: Path, work_tmp: Path):
        self.legacy = legacy
        self.rust = rust
        self.cwd = cwd
        self.tmp = work_tmp
        self.env = py_env(legacy)
        self.results = []
        self.sections = {}

    def py(self, args):
        return run_cmd([sys.executable, "-X", "utf8", "-m", "mrqc.cli", *args], self.cwd, self.env)

    def legacy_module(self, module, args):
        return run_cmd([sys.executable, "-X", "utf8", "-m", module, *args], self.cwd, self.env)

    def rs(self, args):
        return run_cmd([str(self.rust), *args], self.cwd)

    def record(self, section, name, legacy, rust, norm_stdout=None, norm_stderr=None, extra=None):
        ls, rs = legacy["stdout"], rust["stdout"]
        le, re_ = legacy["stderr"], rust["stderr"]
        def apply_norm(norm, legacy_bytes, rust_bytes):
            if norm is None:
                return legacy_bytes, rust_bytes
            if isinstance(norm, tuple):
                return norm[0](legacy_bytes), norm[1](rust_bytes)
            return norm(legacy_bytes), norm(rust_bytes)
        ls, rs = apply_norm(norm_stdout, ls, rs)
        le, re_ = apply_norm(norm_stderr, le, re_)
        ok = legacy["rc"] == rust["rc"] and ls == rs and le == re_
        detail = ""
        if not ok:
            bits = []
            if legacy["rc"] != rust["rc"]:
                bits.append("rc legacy=%s rust=%s" % (legacy["rc"], rust["rc"]))
            if ls != rs:
                bits.append("stdout diff: " + first_diff(ls, rs))
            if le != re_:
                bits.append("stderr diff: " + first_diff(le, re_))
            detail = " | ".join(bits)
        if extra:
            for k, v in extra.items():
                if not v.get("ok"):
                    ok = False
                    detail += " | %s: %s" % (k, v.get("detail", "mismatch"))
        self.results.append({"section": section, "name": name, "ok": ok, "detail": detail[:4000]})
        self.sections[section] = self.sections.get(section, 0) + 1
        return ok

    def compare_cli(self, section, name, args, norm_stdout=None, norm_stderr=None):
        return self.record(section, name, self.py(args), self.rs(args), norm_stdout, norm_stderr)


def main(argv=None):
    ap = argparse.ArgumentParser(description="mrqc legacy-vs-rust differential harness")
    ap.add_argument("--legacy", default=os.environ.get("LEGACY_REPO", str(ROOT.parent / "legacy")))
    ap.add_argument("--rust", default=os.environ.get("MRQC_RUST", str(ROOT / "target" / "release" / ("mrqc.exe" if os.name == "nt" else "mrqc"))))
    ap.add_argument("--json", default="")
    ap.add_argument("--md", default="")
    ap.add_argument("--quiet", action="store_true")
    args = ap.parse_args(argv)

    legacy = Path(args.legacy).resolve()
    rust = Path(args.rust).resolve()
    if not (legacy / "src" / "mrqc").is_dir():
        print("legacy repo not found: %s" % legacy, file=sys.stderr)
        return 2
    if not rust.is_file():
        print("rust binary not found: %s" % rust, file=sys.stderr)
        return 2
    cwd = ROOT
    tmp = Path(tempfile.mkdtemp(prefix="mrqc_diff_"))
    h = Harness(legacy, rust, cwd, tmp)
    t0 = time.time()
    try:
        # ---------------- CLI contract / argparse -------------
        cli_cases = [
            ("version", ["--version"]),
            ("help_root", ["--help"]),
            ("help_demo", ["demo", "-h"]),
            ("help_parse", ["parse", "-h"]),
            ("help_check", ["check", "-h"]),
            ("help_run", ["run", "-h"]),
            ("help_benchmark", ["benchmark", "-h"]),
            ("no_args", []),
            ("unknown_command", ["foo"]),
            ("parse_missing_required", ["parse"]),
            ("parse_missing_value", ["parse", "--input"]),
            ("parse_unrecognized_extra", ["parse", "--input", "data/samples/cap_001", "extra"]),
            ("parse_unknown_opt", ["parse", "--input", "data/samples/cap_001", "--json"]),
            ("check_unknown_opt_missing_req", ["check", "--json"]),
            ("run_report_missing_value", ["run", "--input", "x", "--report"]),
            ("bench_unknown_opt_value_missing", ["benchmark", "--data"]),
            ("bench_no_name", ["benchmark"]),
            ("bench_invalid_choice", ["benchmark", "foo"]),
            ("bench_invalid_float", ["benchmark", "parse", "--min-f1", "abc"]),
            ("bench_missing_second_value", ["benchmark", "parse", "--min-f1", "0.5", "--min-detection-rate"]),
            ("parse_input_equals", ["parse", "--input=data/samples/cap_001"]),
        ]
        for name, argv_ in cli_cases:
            h.compare_cli("cli_contract", name, argv_)
        h.compare_cli("cli_contract", "demo", ["demo"], norm_stdout=norm_demo_stdout)

        # ---------------- parse: 60 samples + 54 paired -------------
        data_dirs = sorted([p for p in (cwd / "data" / "samples").iterdir() if p.is_dir()])
        data_dirs += sorted([p for p in (cwd / "data" / "paired").iterdir() if p.is_dir()])
        for d in data_dirs:
            rel = "data/" + d.parent.name + "/" + d.name
            h.compare_cli("parse", rel, ["parse", "--input", rel])

        # ---------------- check: same 114 records -------------
        # Known legacy defect (v0.2.0): R-TL-08 ctx does min(r for r in reports if h > r),
        # which raises ValueError when handling precedes every report (cap_007/cap_009).
        # Those records are asserted separately (legacy crashes, Rust emits the finding).
        known_bug = []
        for d in data_dirs:
            rel = "data/" + d.parent.name + "/" + d.name
            lres = h.py(["check", "--input", rel])
            rres = h.rs(["check", "--input", rel])
            lerr = lres["stderr"].decode("utf-8", errors="replace")
            if lres["rc"] != 0 and "min() iterable argument is empty" in lerr:
                ok = False
                try:
                    findings = json.loads(rres["stdout"].decode("utf-8"))
                    ok = rres["rc"] == 0 and not lres["stdout"] and any(
                        f["rule_id"] == "R-TL-08" and f["status"] == "fail" for f in findings)
                except Exception:
                    ok = False
                lres = dict(lres, rc=0, stdout=b"", stderr=b"")
                rres = dict(rres, rc=0, stdout=b"", stderr=b"")
                h.record("known_legacy_bug_fixed", rel, lres, rres)
                h.results[-1]["ok"] = ok
                h.results[-1]["detail"] = (
                    "legacy v0.2.0: check crashes (ValueError: min() iterable argument is empty, R-TL-08 ctx sign bug); "
                    "Rust: rc=0 + R-TL-08 fail finding") if ok else "unexpected behavior on legacy-bug record"
                known_bug.append(rel)
                continue
            h.record("check", rel, lres, rres)

        # ---------------- run: 54 paired + 6 samples (timings normalized) -------------
        run_dirs = [
            p for p in data_dirs if p.parent.name == "paired"
        ] + [
            p for p in data_dirs if p.parent.name == "samples" and p.name in (
                "cap_001", "cap_002", "appendicitis_001", "appendicitis_002", "gallstone_001", "gallstone_003")
        ]
        for d in run_dirs:
            rel = "data/" + d.parent.name + "/" + d.name
            h.compare_cli("run", rel, ["run", "--input", rel],
                          norm_stdout=strip_timings_json, norm_stderr=norm_run_stderr)

        # ---------------- edge input directories -------------
        # known legacy crash reproduced on run
        for rel in known_bug:
            lres = h.py(["run", "--input", rel])
            rres = h.rs(["run", "--input", rel])
            lerr = lres["stderr"].decode("utf-8", errors="replace")
            ok = lres["rc"] == 1 and "min() iterable argument is empty" in lerr and not lres["stdout"]
            if ok:
                try:
                    obj = json.loads(rres["stdout"].decode("utf-8"))
                    ok = rres["rc"] == 0 and obj["summary"]["overall"] == "fail" and any(
                        f["rule_id"] == "R-TL-08" and f["status"] == "fail" for f in obj["findings"])
                except Exception:
                    ok = False
            h.record("known_legacy_bug_fixed", "run " + rel, dict(lres, rc=0, stdout=b"", stderr=b""),
                     dict(rres, rc=0, stdout=b"", stderr=b""))
            h.results[-1]["ok"] = ok
            h.results[-1]["detail"] = (
                "legacy v0.2.0: run fails (rc=1, ValueError: min() iterable argument is empty); "
                "Rust: rc=0, overall=fail with R-TL-08 finding") if ok else "unexpected behavior on legacy-bug run"

        edge = tmp / "edge"
        (edge / "empty").mkdir(parents=True)
        (edge / "unknown").mkdir(parents=True)
        (edge / "unknown" / "mystery.txt").write_text("天书一份\n", encoding="utf-8")
        dup = edge / "duplicate"
        shutil.copytree(cwd / "data" / "samples" / "cap_001", dup)
        shutil.copy(dup / "admission.txt", dup / "admission_copy.txt")
        no_complaint = edge / "no_complaint"
        shutil.copytree(cwd / "data" / "samples" / "cap_001", no_complaint)
        lines = [ln for ln in (no_complaint / "admission.txt").read_text(encoding="utf-8").splitlines()
                 if not ln.startswith("主诉：")]
        (no_complaint / "admission.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        missing_dir = edge / "no_such_dir"
        for name, target in (("empty", edge / "empty"), ("unknown_txt", edge / "unknown"),
                             ("duplicate_part", dup), ("missing_complaint", no_complaint),
                             ("nonexistent_dir", missing_dir)):
            for cmd in ("parse", "check"):
                rel = str(target)
                h.compare_cli("edge_%s" % cmd, name, [cmd, "--input", rel])
            h.compare_cli("edge_run", name, ["run", "--input", str(target)],
                          norm_stdout=strip_timings_json, norm_stderr=norm_run_stderr)

        # ---------------- benchmarks -------------
        h.compare_cli("benchmark", "parse_default", ["benchmark", "parse"])
        h.compare_cli("benchmark", "parse_paired", ["benchmark", "parse", "--data", "data/paired"])
        h.compare_cli("benchmark", "parse_gate_fail", ["benchmark", "parse", "--min-f1", "1.1"])
        h.compare_cli("benchmark", "parse_missing_dir", ["benchmark", "parse", "--data", "data/nope"])
        h.compare_cli("benchmark", "detect_default", ["benchmark", "detect"])
        h.compare_cli("benchmark", "detect_gate_fail", ["benchmark", "detect", "--min-detection-rate", "1.1"])
        h.compare_cli("benchmark", "detect_missing_dir", ["benchmark", "detect", "--data", "data/nope"])
        h.compare_cli("benchmark", "detect_on_samples", ["benchmark", "detect", "--data", "data/samples"])
        h.compare_cli("benchmark", "parse_double_dash_equals", ["benchmark", "parse", "--min-f1=1.1"])

        # ---------------- datagen (byte-for-byte tree + stdout) -------------
        for label, rust_args, legacy_args in (
            ("clean_small", ["--count", "9", "--seed", "20261003"], ["--count", "9", "--seed", "20261003"]),
            ("paired_small", ["--paired", "--per-defect", "2", "--clean-controls", "6", "--seed", "20261004"],
             ["--paired", "--per-defect", "2", "--clean-controls", "6", "--seed", "20261004"]),
        ):
            rdir = tmp / ("dg_rust_" + label)
            ldir = tmp / ("dg_legacy_" + label)
            lres = h.legacy_module("mrqc.datagen", ["--out", str(ldir), *legacy_args])
            rres = h.rs(["datagen", "--out", str(rdir), *rust_args])
            lt, rt = tree_hash(ldir), tree_hash(rdir)
            ok_tree = lt == rt
            detail = "" if ok_tree else "tree mismatch files legacy=%d rust=%d" % (len(lt), len(rt))
            if not ok_tree:
                bad = [k for k in sorted(set(lt) | set(rt)) if lt.get(k) != rt.get(k)]
                detail += " bad=%s" % bad[:5]

            def make_norm(d):
                return lambda b: b.replace(str(d).encode("utf-8"), b"<OUT>")

            h.record("datagen", label, lres, rres,
                     norm_stdout=(make_norm(ldir), make_norm(rdir)),
                     norm_stderr=(make_norm(ldir), make_norm(rdir)),
                     extra={"tree": {"ok": ok_tree, "detail": detail}})
        lres = h.legacy_module("mrqc.datagen", ["--verify", "data/samples", "data/paired"])
        rres = h.rs(["datagen", "--verify", "data/samples", "data/paired"])
        h.record("datagen", "verify_repo_datasets", lres, rres)
        # rust tree check against legacy path-normalized stdout only above; verify legacy==rust
        # NOTE: h.record compares rust vs legacy outputs; path normalization applied to both.

        # ---------------- docx report -------------
        rep_dir = tmp / "reports"
        rep_dir.mkdir()
        report_records = [
            "data/samples/cap_001",
            "data/samples/appendicitis_001",
            "data/paired/defect_C-LAB-02_01",
            "data/paired/ctrl_gallstone_02",
        ]
        for i, rec in enumerate(report_records):
            lrep = "_diff_legacy_%d.docx" % i
            rrep = "_diff_rust_%d.docx" % i
            lres = h.py(["run", "--input", rec, "--report", lrep])
            rres = h.rs(["run", "--input", rec, "--report", rrep])
            lfile, rfile = cwd / lrep, cwd / rrep
            extra = {}
            try:
                ldoc = docx_structure(lfile)
                rdoc = docx_structure(rfile)
                same_text = ldoc["paragraphs"] == rdoc["paragraphs"] and ldoc["tables"] == rdoc["tables"]
                detail = "" if same_text else "docx text mismatch"
                if not same_text:
                    lp, rp = ldoc["paragraphs"], rdoc["paragraphs"]
                    detail += " paragraphs legacy=%d rust=%d" % (len(lp), len(rp))
                    for j in range(min(len(lp), len(rp))):
                        if lp[j] != rp[j]:
                            detail += " first paragraph diff #%d legacy=%r rust=%r" % (j, lp[j][:80], rp[j][:80])
                            break
                    if ldoc["tables"] != rdoc["tables"]:
                        detail += " tables differ"
                extra["docx_text"] = {"ok": same_text, "detail": detail}
                extra["docx_zero_external_links"] = {"ok": rdoc["external_rels"] == [],
                                                "detail": "rust external rels=%s" % rdoc["external_rels"]}
                core_ok = ("created" not in rdoc["core_xml"] and "modified" not in rdoc["core_xml"]
                           and "creator" not in rdoc["core_xml"])
                extra["docx_no_timestamps_or_username"] = {"ok": core_ok, "detail": "core.xml=%r" % rdoc["core_xml"][:100]}
            finally:
                for f in (lfile, rfile):
                    try:
                        if f.exists():
                            f.unlink()
                    except OSError:
                        pass
            h.record("report", rec, lres, rres,
                     norm_stdout=strip_timings_json,
                     norm_stderr=lambda b, l=lrep, r=rrep: norm_report_path(norm_report_path(norm_run_stderr(b), l), r),
                     extra=extra)
        # determinism: two rust exports are byte-identical
        f1, f2 = cwd / "_det_1.docx", cwd / "_det_2.docx"
        try:
            h.rs(["run", "--input", "data/paired/defect_C-LAB-02_01", "--report", "_det_1.docx"])
            h.rs(["run", "--input", "data/paired/defect_C-LAB-02_01", "--report", "_det_2.docx"])
            b1 = f1.read_bytes() if f1.exists() else b""
            b2 = f2.read_bytes() if f2.exists() else b""
            det_ok = len(b1) > 0 and b1 == b2
        finally:
            for f in (f1, f2):
                try:
                    if f.exists():
                        f.unlink()
                except OSError:
                    pass
        h.results.append({"section": "report", "name": "deterministic_bytes", "ok": det_ok,
                          "detail": "" if det_ok else "two exports differ or empty"})
        h.sections["report"] = h.sections.get("report", 0) + 1
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    total = len(h.results)
    passed = sum(1 for r in h.results if r["ok"])
    failed = [r for r in h.results if not r["ok"]]
    elapsed = time.time() - t0
    summary = {
        "total": total,
        "passed": passed,
        "failed": len(failed),
        "seconds": round(elapsed, 2),
        "sections": h.sections,
        "failures": failed,
        "results": h.results,
    }
    if args.json:
        Path(args.json).parent.mkdir(parents=True, exist_ok=True)
        Path(args.json).write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    md = ["# mrqc differential harness", "",
          "- legacy: `%s`" % legacy,
          "- rust: `%s`" % rust,
          "- result: **%d / %d passed** (%d failed) in %.1fs" % (passed, total, len(failed), elapsed),
          "", "| section | cases |", "|---|---|"]
    for k in sorted(h.sections):
        md.append("| %s | %d |" % (k, h.sections[k]))
    if failed:
        md += ["", "## Differences", ""]
        for r in failed[:50]:
            md.append("- **%s / %s**: %s" % (r["section"], r["name"], r["detail"][:600]))
    if args.md:
        Path(args.md).parent.mkdir(parents=True, exist_ok=True)
        Path(args.md).write_text("\n".join(md) + "\n", encoding="utf-8")
    if not args.quiet:
        print("diff_harness: %d/%d passed, %d failed (%.1fs)" % (passed, total, len(failed), elapsed))
        for r in failed[:20]:
            print("  FAIL [%s] %s: %s" % (r["section"], r["name"], r["detail"][:500]))
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main())
