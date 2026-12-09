"""Fails when the repository tracks, or `git add -A` would add, something that must stay local (D-115).

Checks the files `git ls-files` lists plus the ones `git ls-files --others --exclude-standard` lists:

- paths: `data/`, dumps and keys, `.env` files, backups, snapshots, uploads, the Service 5 sources, tool
  state and the files CLAUDE.md says never to commit;
- text content: a private-key header, a database URL with a real password, 64 hex characters next
  to a key name, and the committer's email (read from `git config user.email` at run time).

A finding is printed as `path:line: rule`, never the text that matched. `KNOWN` holds the findings that
wait for an owner decision, by path and the most matches each may have: one more fails.

    python scripts/git_hygiene.py
    python scripts/git_hygiene.py --self-test
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAX_TEXT = 2_000_000  # bigger files are data, not source: skipped
SKIP_HEX = {"Cargo.lock", "package-lock.json", "SHA256SUMS"}  # checksums, not keys
ENV_EXAMPLES = {".env.example", ".env.nas.example"}
PLACEHOLDERS = {"postgres", "password", "change-me", "changeme", "secret"}
BAD_DIRS = {"backups", "snapshots", "uploads", ".serena", ".vscode"}
BAD_SUFFIXES = (".dump", ".sql", ".smpkg", ".enc", ".key", ".pem", ".stackdump")
SOURCES = "docs/merge/unified-integration/sources/"

PEM = re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")
DB_URL = re.compile(r"postgres(?:ql)?://[^:/\s@\"']+:([^@\s\"']*)@")
HEX64 = re.compile(r"(?<![0-9A-Za-z])[0-9A-Fa-f]{64}(?![0-9A-Za-z])")
KEY_NAME = re.compile(r"(?i)\bkey\b|_key(?:_|\b)|key\s*[=:]")

# path -> (most findings allowed, why it waits and which owner question settles it). Never a value.
KNOWN = {
    ".github/workflows/nas-container.yml": (1, "the throwaway password of the CI job's own disposable database"),
    ".github/workflows/e2e.yml": (1, "the throwaway password of the CI job's own disposable database"),
    "e2e/tests/00-guard.spec.ts": (5, "made-up URLs the e2e guard's own tests feed it (and the CI job's throwaway database)"),
    "scripts/schema_inventory.py": (2, "a usage example and a made-up URL in its self-test"),
}


def path_rules(path):
    """Why a path may not be committed (empty when it may)."""
    parts = path.split("/")
    name = parts[-1]
    out = []
    if parts[0] == "data":
        out.append("data folder")
    if name.endswith(BAD_SUFFIXES):
        out.append("dump, key, package or dump-like file")
    if (name == ".env" or name.startswith(".env.")) and name not in ENV_EXAMPLES:
        out.append("environment file")
    if BAD_DIRS.intersection(parts[:-1]):
        out.append("backups, snapshots, uploads or tool state folder")
    if path.startswith(SOURCES) and path != SOURCES + "README.md":
        out.append("Service 5 source file")
    if name == "PLAN_MERGE_SERVICE5.md" or path == "USER_ACCOUNT_AUDIT.md":
        out.append("private working document")
    return out


def placeholder(password):
    return password.lower() in PLACEHOLDERS or password[:1] in "$<{" or re.fullmatch(r"[*xX]+", password) is not None


def text_rules(path, text, email=""):
    """(line, rule) for each finding in a text file."""
    name = path.rsplit("/", 1)[-1]
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if PEM.search(line):
            out.append((n, "private key"))
        if any(m.group(1) and not placeholder(m.group(1)) for m in DB_URL.finditer(line)):
            out.append((n, "database URL with a password"))
        if name not in SKIP_HEX and HEX64.search(line) and (name.endswith(".key") or KEY_NAME.search(line)):
            out.append((n, "64 hex characters beside a key name"))
        if email and email.lower() in line.lower():
            out.append((n, "the committer's email"))
    return out


def scan(files, email=""):
    """Findings (path, line, rule) for `{path: bytes or None}`; None is a file that is not there."""
    out = []
    for path in sorted(files):
        out += [(path, 0, r) for r in path_rules(path)]
        data = files[path]
        if data is None or len(data) > MAX_TEXT or b"\0" in data[:8192]:
            continue
        out += [(path, n, r) for n, r in text_rules(path, data.decode("utf-8", "replace"), email)]
    return out


def judge(findings, known=None):
    """(unknown findings, {path: count} of the known ones)."""
    known = KNOWN if known is None else known
    per = {}
    for f in findings:
        per.setdefault(f[0], []).append(f)
    unknown, seen = [], {}
    for path, fs in per.items():
        if path in known and len(fs) <= known[path][0]:
            seen[path] = len(fs)
        else:
            unknown += fs
    return sorted(unknown), seen


def report(findings, known=None):
    """The output lines and the exit code. A line names the place and the rule, never the text."""
    known = KNOWN if known is None else known
    unknown, seen = judge(findings, known)
    lines = [f"{p}:{n}: {r}" if n else f"{p}: {r}" for p, n, r in unknown]
    lines += [f"known: {p} ({c} of {known[p][0]}): {known[p][1]}" for p, c in sorted(seen.items())]
    lines.append(f"{'FAIL' if unknown else 'ok'}: {len(unknown)} unknown findings, {sum(seen.values())} known in {len(seen)} files")
    return lines, 1 if unknown else 0


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, check=True).stdout


def repository_files():
    names = set()
    for extra in ([], ["--others", "--exclude-standard"]):
        names.update(n.decode("utf-8", "replace") for n in git("ls-files", "-z", *extra).split(b"\0") if n)
    files = {}
    for n in names:
        p = ROOT / n
        files[n] = p.read_bytes() if p.is_file() else None
    return files


def self_test():
    # paths
    bad = ["data/x.txt", "a/b.dump", "q.sql", "x.smpkg", "x.enc", "k.key", "c.pem", ".env", "sub/.env.local", "a/backups/x", "snapshots/a/b", "z/uploads/p.png",
           SOURCES + "export.json", ".serena/memories/m.md", ".vscode/settings.json", "PLAN_MERGE_SERVICE5.md", "USER_ACCOUNT_AUDIT.md", "bash.exe.stackdump", "e2e/bash.exe.stackdump"]
    good = [".env.example", ".env.nas.example", SOURCES + "README.md", "docs/user-account/USER_ACCOUNT_AUDIT.md", "backend/src/main.rs", "docs/data/a.md", "scripts/a.py"]
    assert all(path_rules(p) for p in bad), [p for p in bad if not path_rules(p)]
    assert not any(path_rules(p) for p in good), [p for p in good if path_rules(p)]
    # content
    pw = "hunter" + "2pw"
    mail = "dev" + "@example.test"
    pem = "-----BEGIN " + "RSA PRIVATE KEY-----"
    h = "ab" * 32
    assert text_rules("a.txt", pem) == [(1, "private key")]
    assert text_rules("a.txt", f"url = postgres://app:{pw}@db/x") == [(1, "database URL with a password")]
    for ok in ("postgres", "password", "change-me", "changeme", "secret", "$PASS", "${PASS}", "<password>", "{pw}", "****", "xxxx"):
        assert not text_rules("a.txt", f"postgresql://app:{ok}@db/x"), ok
    assert not text_rules("a.txt", "postgres://app@db/x") and not text_rules("a.txt", "postgres://app:@db/x")
    assert text_rules("a.env", f"data_key = {h}") and text_rules("a.env", f"KEY: {h}") and text_rules("a.env", f"DATA_KEY={h}")
    assert text_rules("x.key", h) and not text_rules("x.txt", h), "bare hex is fine outside a .key file"
    assert not text_rules("Cargo.lock", f"key = {h}") and not text_rules("sub/SHA256SUMS", f"{h}  file") and not text_rules("package-lock.json", f"key: {h}")
    assert not text_rules("a.txt", f"monkeys {h}") and not text_rules("a.txt", "key = " + "ab" * 31)
    assert text_rules("a.txt", f"contact {mail.upper()}", mail) == [(1, "the committer's email")] and not text_rules("a.txt", f"contact {mail}", "")
    assert [n for n, _ in text_rules("a.txt", f"ok\n{pem}\nok\n{pem}")] == [2, 4]
    # scan skips binaries and big files, and tolerates a file that is gone
    files = {"a.bin": b"\0" + pem.encode(), "big.txt": b"x" * MAX_TEXT + pem.encode(), "gone.txt": None, "t.txt": pem.encode()}
    assert scan(files) == [("t.txt", 1, "private key")]
    # known paths pass up to their count; one more, or an unknown path, fails
    known = {"app.rs": (1, "a reason"), "bash.exe.stackdump": (1, "a reason")}
    one = scan({"app.rs": f"postgres://u:{pw}@h/d".encode()}, mail)
    assert report(one, known)[1] == 0
    two = scan({"app.rs": f"postgres://u:{pw}@h/d\npostgres://u:{pw}@h/d".encode()}, mail)
    assert report(two, known)[1] == 1, "one more match in a known file fails"
    assert report(scan({"other.rs": f"postgres://u:{pw}@h/d".encode()}), known)[1] == 1, "a new file with a password fails"
    assert report(scan({"bash.exe.stackdump": b"x", "sub/new.stackdump": b"x"}), known)[1] == 1, "a new stackdump fails"
    assert report([], known)[1] == 0 and report(scan({"a.txt": b"fine"}, mail), known)[1] == 0
    # the output never holds the matched text
    out = "\n".join(report(two + scan({"x.txt": f"{mail} postgres://u:{pw}@h/d key = {h}".encode()}, mail), known)[0])
    assert pw not in out and mail not in out and h not in out and "committer's email" in out, out
    # every KNOWN entry names its reason
    assert all(isinstance(n, int) and n > 0 and reason for n, reason in KNOWN.values())
    print("git_hygiene self-test: ok")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    if argv:
        print(__doc__)
        return 2
    email = subprocess.run(["git", "config", "user.email"], cwd=ROOT, capture_output=True).stdout.decode().strip()  # unset: rule skipped
    files = repository_files()
    lines, code = report(scan(files, email))
    print("\n".join(lines))
    print(f"checked {len(files)} files" + ("" if email else " (no committer email set: that rule was skipped)"))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
