# -*- coding: utf-8 -*-
"""数据包 sha256 逐字节对撞（data/ + src/mrqc/knowledge/data/ 冻结数据）。"""
import hashlib
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "data" / "MANIFEST.sha256"
DATA_DIRS = [ROOT / "data", ROOT / "src" / "mrqc" / "knowledge" / "data"]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def listed_files():
    for base in DATA_DIRS:
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*")):
            if p.is_file() and p != MANIFEST:
                yield p.relative_to(ROOT).as_posix()


def main() -> int:
    if not MANIFEST.is_file():
        print("[错误] 缺少数据清单：%s" % MANIFEST, file=sys.stderr)
        return 1
    expected = {}
    for line in MANIFEST.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        digest, rel = line.split("  ", 1)
        expected[rel] = digest
    actual_files = set(listed_files())
    problems = []
    for rel in sorted(actual_files - set(expected)):
        problems.append("未列入清单：%s" % rel)
    for rel in sorted(set(expected) - actual_files):
        problems.append("清单文件缺失：%s" % rel)
    for rel in sorted(set(expected) & actual_files):
        got = sha256(ROOT / rel)
        if got != expected[rel]:
            problems.append("sha256 不一致：%s（期望 %s 实际 %s）" % (rel, expected[rel][:12], got[:12]))
    if problems:
        print("[失败] 数据包对撞失败：%d 个问题" % len(problems), file=sys.stderr)
        for p in problems[:50]:
            print("  - %s" % p, file=sys.stderr)
        return 1
    total_bytes = sum((ROOT / rel).stat().st_size for rel in expected)
    print("[通过] 数据包逐字节一致：%d 个文件 / %d 字节（sha256 清单 data/MANIFEST.sha256）"
          % (len(expected), total_bytes))
    return 0


if __name__ == "__main__":
    sys.exit(main())
