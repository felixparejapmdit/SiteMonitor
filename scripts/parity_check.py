"""Checks the parity register (docs/merge/unified-integration/reports/PARITY_REGISTER.md).

- Every row's Status starts with a term the legend's **Status.** section quotes,
  or is "see <ID>" naming a row that exists.
- Every row marked done (DONE below) cites a test that exists in the tree: an e2e
  spec (`e2e:NN`, and each quoted title found in that spec; "…" stands for
  left-out words), Rust tests (`unit:shared|backend|frontend`, with any
  `file.rs:line` or test function name found in that crate), `py:deploy`, or a
  backticked `*.spec.ts` / `test_*.py` path.
- No `new:PNN-…` placeholder is left on a done row.
- Every Phase is "—" or phases from 14_IMPLEMENTATION_PHASES.md (lists, ranges).

Prints a summary and exits 1 on any error:

    python scripts/parity_check.py
    python scripts/parity_check.py --self-test
"""
import collections
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLAN = ROOT / "docs/merge/unified-integration"
REGISTER = PLAN / "reports/PARITY_REGISTER.md"
DONE = ("Implemented-verified", "Done", "Fixed", "Preserved")
PY = {"deploy": "scripts/test_deploy_nas.py", "route-inventory": "scripts/route_inventory.py", "git-hygiene": "scripts/git_hygiene.py", "wasm-size": "scripts/wasm_size.py"}
REF = re.compile(r"\b(e2e|unit|py):([\w-]+)")


def cells(line):
    """A table row's cells (a `\\|` inside a cell is not a separator)."""
    return [c.strip() for c in re.split(r"(?<!\\)\|", line.strip())[1:-1]]


def vocabulary(text):
    """The statuses the legend quotes, longest first."""
    legend = re.search(r"\*\*Status\.\*\*(.*?)(?=\n\*\*[A-Z][\w ]*\.\*\*|\n## )", text, re.S)
    return sorted(set(re.findall(r'"([^"]+)"', legend.group(1))), key=len, reverse=True) if legend else []


def status_term(status, vocab):
    s = status.replace("**", "").strip()
    return next((v for v in vocab if s == v or (s.startswith(v) and not re.match(r"[\w-]", s[len(v)]))), None)


def phase_ok(cell, phases):
    if cell == "—":
        return True
    for part in re.split(r",\s*", cell):
        m = re.fullmatch(r"(\d\d)(?:\s*–\s*(\d\d))?", part)
        if not m or m.group(1) not in phases or (m.group(2) and (m.group(2) not in phases or m.group(2) <= m.group(1))):
            return False
    return True


def titles(spec):
    """Test and describe titles in a spec, as written (a template literal keeps its `${…}`)."""
    found = re.findall(r"""\b(?:test|describe)(?:\.\w+)*\(\s*(["'`])((?:\\.|(?!\1).)*)\1""", spec.read_text(encoding="utf-8"), re.S)
    return [re.sub(r"\\(.)", r"\1", body) for _, body in found]


def has_title(spec_titles, quoted):
    """A quoted title matches when its parts around each "…" appear in that order in one title."""
    parts = [p.strip() for p in quoted.split("…") if p.strip()]
    for title in spec_titles:
        at = 0
        for part in parts:
            at = title.find(part, at)
            if at < 0:
                break
            at += len(part)
        else:
            return True
    return False


def test_problems(cell):
    """Why a done row's Test ID cell doesn't cite an existing test (empty when it does)."""
    placeholders = re.findall(r"\bnew:P\d+[\w-]*", cell)
    if placeholders:
        return [f"placeholder {p} on a done row" for p in placeholders]
    problems, cited = [], 0
    refs = list(REF.finditer(cell))
    for i, m in enumerate(refs):
        kind, key, rest = m.group(1), m.group(2), cell[m.end():refs[i + 1].start() if i + 1 < len(refs) else len(cell)]
        if kind == "e2e":
            specs = sorted((ROOT / "e2e/tests").glob(f"{key}-*.spec.ts"))
            if len(specs) != 1:
                problems.append(f"e2e:{key}: no spec e2e/tests/{key}-*.spec.ts" if not specs else f"e2e:{key}: {len(specs)} specs match")
                continue
            have = titles(specs[0])
            missing = [q for q in re.findall(r'"([^"]+)"', rest) if not has_title(have, q)]
            problems += [f'e2e:{key}: no test titled "{q}" in {specs[0].name}' for q in missing]
            cited += not missing
        elif kind == "unit":
            src = ROOT / key / "src"
            if not src.is_dir():
                problems.append(f"unit:{key}: no crate {key}/src")
                continue
            bad = []
            for name, first, last in re.findall(r"\b([\w-]+\.rs):(\d+)(?:-(\d+))?", rest):
                files = list(src.rglob(name))
                if not any(len(f.read_text(encoding="utf-8").splitlines()) >= int(last or first) for f in files):
                    bad.append(f"unit:{key}: {name}:{last or first} is not in {key}/src")
            names = re.findall(r"\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b", re.sub(r"[\w-]+\.rs:[\d-]+", "", rest))
            code = "\n".join(f.read_text(encoding="utf-8") for f in src.rglob("*.rs")) if names else ""
            bad += [f"unit:{key}: no test fn {fn} in {key}/src" for fn in names if not re.search(rf"\bfn {fn}\b", code)]
            problems += bad
            cited += not bad
        elif key in PY and (ROOT / PY[key]).exists():
            cited += 1
        else:
            problems.append(f"py:{key}: unknown test file")
    for path in re.findall(r"`([^`]+\.spec\.ts|[^`]*test_[^`]*\.py)`", cell):
        if any((base / path).exists() for base in (ROOT, ROOT / "e2e", ROOT / "e2e/tests")):
            cited += 1
        else:
            problems.append(f"no file {path}")
    if not cited and not problems:
        problems.append("cites no test")
    return problems


def check(text, phases):
    """(rows, status counts, errors) for the register text."""
    vocab = vocabulary(text)
    errors = [] if vocab else ["the legend's **Status.** section quotes no statuses"]
    rows, header = [], None
    for n, line in enumerate(text.split("\n"), 1):
        if not line.startswith("|"):
            header = None
        elif header is None:
            names = cells(line)
            header = names if {"ID", "Phase", "Test ID", "Status"} <= set(names) else []
        elif header and not re.fullmatch(r"\|[\s|:-]*", line.strip()):
            c = cells(line)
            if len(c) != len(header):
                errors.append(f"line {n} ({c[0] if c else '?'}): {len(c)} cells, expected {len(header)} (an unescaped `|`?)")
            else:
                rows.append(dict(zip(header, c)))
    ids = {r["ID"] for r in rows}
    for ident, count in collections.Counter(r["ID"] for r in rows).items():
        if count > 1:
            errors.append(f"{ident}: duplicate ID ({count} rows)")
    counts = collections.Counter()
    for r in rows:
        status, term = r["Status"], status_term(r["Status"], vocab)
        see = re.fullmatch(r"see (\S+)", status.replace("**", "").strip())
        counts[term or ("see <ID>" if see else "not in the legend")] += 1
        if see and see.group(1) not in ids:
            errors.append(f"{r['ID']}: points to {see.group(1)}, which is not a row")
        elif not term and not see:
            errors.append(f'{r["ID"]}: status "{status[:70]}" does not start with a legend term ({", ".join(sorted(vocab))})')
        if term in DONE:
            errors += [f"{r['ID']}: {term} but {p}" for p in test_problems(r["Test ID"])]
        if not phase_ok(r["Phase"], phases):
            errors.append(f'{r["ID"]}: phase "{r["Phase"]}" is not "—" or phases {min(phases)}–{max(phases)}')
    return rows, counts, errors


def rollup(rows):
    """Refresh section summaries without changing their IDs, sources or requirements."""
    matrix = PLAN / "02_FEATURE_PARITY_MATRIX.md"
    lines = matrix.read_text(encoding="utf-8").splitlines()
    vocab = vocabulary(REGISTER.read_text(encoding="utf-8"))
    for n, line in enumerate(lines):
        c = cells(line) if line.startswith("|") else []
        if len(c) != 6 or not re.fullmatch(r"(?:HOST|AUTH|RES|BMP)-\d+", c[0]):
            continue
        source, number = c[0].split("-")
        prefix = f"{source}-{int(number):03}-"
        atomic = [r for r in rows if r["ID"].startswith(prefix)]
        if not atomic:
            if not c[3].startswith("Heading only"):
                raise ValueError(f"{c[0]}: section has no atomic rows")
            continue
        statuses = collections.Counter(status_term(r["Status"], vocab) or "linked" for r in atomic)
        c[3] = f"{len(atomic)} atomic: " + ", ".join(f"{v} {k}" for k, v in statuses.most_common())
        tests = sorted({m.group(0) for r in atomic for m in REF.finditer(r["Test ID"])})
        c[5] = "; ".join(tests) if tests else "Pending; see atomic register"
        lines[n] = "| " + " | ".join(c) + " |"
    matrix.write_text("\n".join(lines) + "\n", encoding="utf-8")


def self_test():
    assert cells(r"| a | b \| c | d |") == ["a", r"b \| c", "d"]
    phases = {f"{n:02}" for n in range(22)}
    assert all(phase_ok(c, phases) for c in ("—", "02", "09, 13", "13–16", "10, 11, 12"))
    assert not any(phase_ok(c, phases) for c in ("", "2", "22", "16–13", "13-16", "-", "TBD"))
    vocab = vocabulary('**Status.** "Done" or "Partly done" or "Pending".\n\n**Privacy.** "Nope"')
    assert vocab == ["Partly done", "Pending", "Done"], vocab
    assert status_term("Partly done in Phase 05: x", vocab) == "Partly done" and status_term("**Done**", vocab) == "Done"
    assert status_term("Partly fixed in Phase 02", vocab) is None and status_term("Done-ish", vocab) is None
    assert has_title(["sign-in: wrong password is refused, sign out ends the session"], "…sign out ends the session")
    assert has_title(["the pages: list, filter, the printed SM-F01"], "the pages: … the printed SM-F01")
    assert has_title(["every control works for ${role}"], "every control works for…")
    assert not has_title(["the printed SM-F01: the pages"], "the pages: … the printed SM-F01")
    assert test_problems("new:P02-x") == ["placeholder new:P02-x on a done row"]
    assert test_problems("—") == ["cites no test"] and test_problems("e2e:99") == ["e2e:99: no spec e2e/tests/99-*.spec.ts"]
    assert test_problems("py:deploy") == [] and test_problems("py:nope") == ["py:nope: unknown test file"]
    assert test_problems("unit:shared") == [] and test_problems("unit:shared no_such_test_fn")
    text = ('**Status.** "Done", "Pending".\n\n## Rows\n\n| ID | Phase | Test ID | Status |\n|---|---|---|---|\n'
            "| A-1 | 02 | py:deploy | Done in Phase 02 |\n| A-2 | 22 | — | Pending |\n| A-3 | — | — | see A-1 |\n| A-4 | — | — | see A-9 |\n| A-5 | — | — | Open |\n")
    rows, counts, errors = check(text, phases)
    assert len(rows) == 5 and counts["Done"] == 1 and counts["see <ID>"] == 2, counts
    assert [e.split(":")[0] for e in errors] == ["A-2", "A-4", "A-5"], errors
    _, _, errors = check(text + "| A-1 | 02 | py:deploy | Done |\n", phases)
    assert any("duplicate ID" in e for e in errors), errors


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        print("parity_check self-test passed")
        return
    phases = set(re.findall(r"^## Phase (\d\d)\b", (PLAN / "14_IMPLEMENTATION_PHASES.md").read_text(encoding="utf-8"), re.M))
    rows, counts, errors = check(REGISTER.read_text(encoding="utf-8").replace("\r\n", "\n"), phases)
    done = sum(counts[t] for t in DONE)
    print(f"{REGISTER.relative_to(ROOT).as_posix()}: {len(rows)} rows")
    print("Status: " + ", ".join(f"{k} {v}" for k, v in counts.most_common()))
    print(f"Done rows ({' / '.join(DONE)}): {done}; rows with errors: {len({e.split(':')[0] for e in errors})}")
    if errors:
        print(f"\n{len(errors)} errors:")
        print("\n".join(f"- {e}" for e in errors))
        sys.exit(1)
    if sys.argv[1:] == ["--rollup"]:
        rollup(rows)
        print("Section matrix refreshed from the atomic register.")
    print("No errors.")


if __name__ == "__main__":
    main()
