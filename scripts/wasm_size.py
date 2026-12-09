"""Fails when the web app's WebAssembly file grows past its size budget (D-116).

    python scripts/wasm_size.py [file or folder]
    python scripts/wasm_size.py --self-test

With no path it takes the newest `*_bg-*.wasm` under `target/` by modification time; a folder is searched
the same way. It prints the raw and gzip (level 9) sizes.
"""
import gzip
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAX_RAW = 9_600_000  # about 15% over the 8.32 MB measured in Phase 20; Phase 03 was 5.67 MB
MAX_GZIP = 3_100_000  # about 15% over the 2.70 MB measured in Phase 20, what a slow link downloads


def newest(folder):
    found = sorted(Path(folder).rglob("*_bg-*.wasm"), key=lambda p: p.stat().st_mtime)
    return found[-1] if found else None


def check(raw, packed):
    """The problems with these sizes (empty when within budget)."""
    out = []
    if raw > MAX_RAW:
        out.append(f"raw {raw:,} bytes is over the {MAX_RAW:,} budget")
    if packed > MAX_GZIP:
        out.append(f"gzip {packed:,} bytes is over the {MAX_GZIP:,} budget")
    return out


def measure(path):
    data = Path(path).read_bytes()
    return len(data), len(gzip.compress(data, 9))


def self_test():
    with tempfile.TemporaryDirectory() as d:
        small, big = Path(d, "app_bg-aaa.wasm"), Path(d, "sub", "app_bg-bbb.wasm")
        big.parent.mkdir()
        small.write_bytes(b"\0asm" * 1000)
        big.write_bytes(b"\0asm" + b"x" * 100)
        import os
        os.utime(small, (1, 1))
        assert newest(d) == big, "the newest by modification time"
        os.utime(big, (0, 0))
        assert newest(d) == small and newest(Path(d, "sub")) == big and newest(Path(d, "none")) is None
        raw, packed = measure(small)
        assert raw == 4000 and 0 < packed < raw
        assert not check(raw, packed)
    assert not check(MAX_RAW, MAX_GZIP), "the budget itself passes"
    assert len(check(MAX_RAW + 1, 0)) == 1 and len(check(0, MAX_GZIP + 1)) == 1 and len(check(MAX_RAW + 1, MAX_GZIP + 1)) == 2
    print("wasm_size self-test: ok")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    if len(argv) > 1 or argv[:1] == ["--help"]:
        print(__doc__)
        return 2
    path = Path(argv[0]) if argv else ROOT / "target"
    if path.is_dir():
        path = newest(path)
    if path is None or not path.is_file():
        print(f"no *_bg-*.wasm found{' under ' + argv[0] if argv else ' under target/'}")
        return 2
    raw, packed = measure(path)
    print(f"{path}\n  raw  {raw:>10,} bytes (budget {MAX_RAW:,})\n  gzip {packed:>10,} bytes (budget {MAX_GZIP:,})")
    problems = check(raw, packed)
    print("\n".join(f"FAIL: {p}" for p in problems) if problems else "ok: within budget")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
