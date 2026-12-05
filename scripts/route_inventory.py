"""Route inventory for the unified integration (docs/merge/unified-integration).

Reads the API router, each handler's checks, the role defaults and the
front-end routes, and prints a Markdown inventory: every route, the checks it
makes and what each role gets by default. Re-run after any route or
permission change:

    python scripts/route_inventory.py > docs/merge/unified-integration/reports/ROUTE_INVENTORY.md

This is static reading, not proof. Rows marked "review" need a human look.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "backend" / "src"
ROUTES = SRC / "routes"
ROLES = ["VipClient", "OfficeAdmin", "SiteMonitor"]
SCOPE_CALLS = ["require_zone", "require_domain", "require_job", "require_visible", "require_package", "Scope::load", "sees_domain", "works_in"]


def read(p):
    return Path(p).read_text(encoding="utf-8")


def skip_literal(t, i):
    """Index just past a string/char literal starting at i, or i if none."""
    if t.startswith('r#"', i):
        return t.index('"#', i + 3) + 2
    if t[i] == '"':
        j = i + 1
        while t[j] != '"':
            j += 2 if t[j] == "\\" else 1
        return j + 1
    if t[i] == "'" and i + 2 < len(t) and t[i + 2] == "'":
        return i + 3
    if t[i] == "'" and t[i + 1] == "\\":
        return t.index("'", i + 2) + 1
    return i


def match_close(t, i, open_ch, close_ch):
    depth = 0
    while i < len(t):
        j = skip_literal(t, i)
        if j != i:
            i = j
            continue
        if t[i] == open_ch:
            depth += 1
        elif t[i] == close_ch:
            depth -= 1
            if depth == 0:
                return i
        i += 1
    raise ValueError("unbalanced")


def line_of(t, i):
    return t.count("\n", 0, i) + 1


PERMS = re.findall(r"^\s*([A-Z]\w+),", read(ROOT / "shared/src/access.rs").split("pub enum Permission {", 1)[1].split("}", 1)[0], re.M)
DEFAULTS = {}
_rd = read(ROOT / "shared/src/access.rs").split("pub fn role_defaults", 1)[1]
for role, body in re.findall(r"UserRole::(\w+)\s*=>\s*&\[(.*?)\]", _rd, re.S):
    DEFAULTS.setdefault(role, set(re.findall(r"\b([A-Z]\w+)\b", body)) & set(PERMS))


def routes_in(path, layer):
    t = read(path)
    out = []
    private_at = t.find("let private") if path.name == "mod.rs" and path.parent == ROUTES else -1
    for m in re.finditer(r'\.route\(\s*"([^"]+)"', t):
        close = match_close(t, m.start() + len(".route"), "(", ")")
        args = t[m.start():close]
        lay = layer
        if private_at >= 0:
            lay = "public" if m.start() < private_at else "signed in"
        for method, ref in re.findall(r"\b(get|post|put|delete|patch)\(\s*([\w:]+)\s*\)", args):
            out.append({"path": "/api" + m.group(1), "method": method.upper(), "ref": ref, "file": path, "layer": lay})
    return out, len(re.findall(r'\.route\(\s*"', t))


def resolve(ref, file):
    parts = ref.split("::")
    name, mods = parts[-1], parts[:-1]
    if mods and mods[0] == "crate":
        base, mods = SRC, mods[1:]
    elif mods and mods[0] == "super":
        base, mods = file.parent.parent if file.name == "mod.rs" else file.parent, mods[1:]
    else:
        base = file.parent
    if not mods:
        return file, name
    p = base.joinpath(*mods)
    return (p.with_suffix(".rs") if p.with_suffix(".rs").exists() else p / "mod.rs"), name


def fn_body(t, name):
    m = re.search(rf"\bfn\s+{name}\s*[<(]", t)
    if not m:
        return None, None
    start = t.index("{", match_close(t, t.index("(", m.start()), "(", ")"))
    return t[start:match_close(t, start, "{", "}") + 1], line_of(t, m.start())


def perm_list(expr, t):
    if expr.startswith("&["):
        return [p for p in re.findall(r"\b([A-Z]\w+)\b", expr) if p in PERMS]
    c = re.search(rf"const\s+{expr}\s*:\s*&\[Permission\]\s*=\s*&\[(.*?)\];", t, re.S)
    return [p for p in re.findall(r"\b([A-Z]\w+)\b", c.group(1)) if p in PERMS] if c else ["?" + expr]


def checks(body, t, name, depth=0):
    g = {"all": set(), "any": [], "can": set(), "scope": set(), "roles": set(), "vip_hard": False, "via": set(), "forbid": "forbidden(" in body}
    g["all"] |= {p for p in re.findall(r"\.require\(\s*(?:Permission::)?(\w+)\s*\)", body) if p in PERMS}
    for p in re.findall(r"\bneed\(\s*&?[\w.]+\s*,\s*(?:Permission::)?(\w+)\s*\)", body):
        g["all"].add(p)
        g["vip_hard"] = True
    for fn, expr in re.findall(r"\b(need_any|require_any)\(\s*&?[\w.]+\s*,\s*(&\[[^\]]*\]|\w+)\s*\)", body):
        g["any"].append(perm_list(expr, t))
        g["vip_hard"] |= fn == "need_any"
    g["can"] |= {p for p in re.findall(r"\.can\(\s*(?:Permission::)?(\w+)\s*\)", body) if p in PERMS}
    g["scope"] |= {s for s in SCOPE_CALLS if re.search(rf"\b{re.escape(s)}\b", body)}
    g["roles"] |= set(re.findall(r"UserRole::(\w+)", body)) | ({"is_staff"} if ".is_staff()" in body else set()) | ({"role"} if re.search(r"\.role\b", body) else set())
    if depth < 2:  # two levels of local helpers (same file)
        for h in sorted(set(re.findall(r"\b([a-z_]\w*)\(", body)) - {name}):
            hb, _ = fn_body(t, h)
            if hb and h not in ("need", "need_any", "require_any"):
                sub = checks(hb, t, h, depth + 1)
                if sub["all"] or sub["any"] or sub["scope"] or sub["roles"] or sub["can"]:
                    g["via"].add(h)
                for k in ("all", "can", "scope", "roles"):
                    g[k] |= sub[k]
                g["any"] += sub["any"]
                g["vip_hard"] |= sub["vip_hard"]
                g["forbid"] |= sub["forbid"]
    return g


def guarded_by_can(g):
    """`if !x.can(P) { return Err(forbidden) }`: a refusal written with `can`."""
    return bool(g["can"]) and g["forbid"] and not (g["all"] or g["any"])


def outcome(r, role):
    if r["layer"] == "public":
        return "yes"
    d = DEFAULTS[role]
    if r["layer"] == "maintenance" and "AccessMaintenance" not in d:
        return "no"
    g = r["g"]
    if g["vip_hard"] and role == "VipClient":
        return "no (hard)"
    groups = g["any"] + ([sorted(g["can"])] if guarded_by_can(g) else [])
    review = ", review" if g["roles"] or guarded_by_can(g) else ""
    if not g["all"] <= d or not all(any(p in d for p in grp) for grp in groups):
        return "no (grantable)" + review
    return ("scoped" if g["scope"] else "yes") + review


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    files =[ROUTES / "mod.rs", ROUTES / "job_orders.rs"] + sorted((ROUTES / "maint").glob("*.rs"))
    rows, declared = [], 0
    for f in files:
        layer = "maintenance" if f.parent.name == "maint" else "signed in"
        rs, n = routes_in(f, layer)
        rows += rs
        declared += n
    unresolved = []
    for r in rows:
        file, name = resolve(r["ref"], r["file"])
        body, line = fn_body(read(file), name) if file.exists() else (None, None)
        if body is None:
            unresolved.append(r["ref"])
            r["g"], r["at"] = checks("", "", name), f"{r['ref']} (not found)"
            continue
        r["g"] = checks(body, read(file), name)
        r["at"] = f"`{file.relative_to(ROOT).as_posix()}:{line}`"
    parsed_routes = len({(r["file"], r["path"]) for r in rows})

    # Front end
    main_rs = read(ROOT / "frontend/src/main.rs")
    fe = re.findall(r'#\[route\("([^"]+)"\)\]\s*(\w+)', main_rs)
    nav, nav_line = fn_body(main_rs, "nav_for")
    spec = read(ROOT / "e2e/tests/36-design-system.spec.ts")
    fixed = re.findall(r'"(/[^"]*)"', spec.split("const fixed = [", 1)[1].split("];", 1)[0])
    extra = [re.sub(r"\$\{[^}]*\}", "*", p) for p in re.findall(r"path:\s*[`\"]([^`\"]+)[`\"]", spec)]
    spec_paths = set(fixed) | set(extra)

    commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    print("# Route inventory (generated)\n")
    print(f"Generated by `scripts/route_inventory.py` at commit `{commit}`. Static reading of the code, not a runtime test; rows marked **review** contain role-specific code and need a human look.\n")
    print("**Columns.** *Layer*: `public` (no sign-in), `signed in` (`auth::guard`), `maintenance` (also `maint::gate`: module on and `AccessMaintenance`). "
          "*Needs*: permissions the handler requires (all of them); *Any of*: groups where one is enough; *Varies with*: permissions tested with `can`, which "
          "either change what is returned or, when the handler (or a helper) also refuses with `forbidden`, act as a refusal (then counted as *any of* and marked review); "
          "*Scope*: zone, domain, job or record checks; *Role code*: role comparisons (`UserRole::…`, `.role`, `is_staff`). Helpers are followed two levels deep in the same file. "
          "*VIP / Admin / Site Monitor*: outcome with the role's **default** permissions (overrides can grant more): `no (grantable)` means an admin can grant it, "
          "`no (hard)` means refused whatever is granted.\n")
    print(f"## API routes ({len(rows)} method + path pairs)\n")
    print("| # | Method | Path | Layer | Handler | Needs | Any of | Varies with | Scope | Role code | VIP | Admin | Site Monitor |")
    print("|---:|---|---|---|---|---|---|---|---|---|---|---|---|")
    for i, r in enumerate(sorted(rows, key=lambda r: (r["path"], r["method"])), 1):
        g = r["g"]
        cells = [str(i), r["method"], f"`{r['path']}`", r["layer"], r["at"], ", ".join(sorted(g["all"])) or "—",
                 " / ".join("(" + " or ".join(x) + ")" for x in g["any"]) or "—", ", ".join(sorted(g["can"])) or "—",
                 ", ".join(sorted(g["scope"])) or "—", ", ".join(sorted(g["roles"])) or "—"] + [outcome(r, role) for role in ROLES]
        print("| " + " | ".join(cells) + " |")
    open_rows = [r for r in rows if r["layer"] != "public" and not (r["g"]["all"] or r["g"]["any"] or r["g"]["roles"] or r["g"]["scope"] or guarded_by_can(r["g"]))]
    print(f"\n**Signed-in routes with no permission, role or scope check found ({len(open_rows)}):** "
          + ", ".join(f"`{r['method']} {r['path']}`" for r in sorted(open_rows, key=lambda r: r["path"])) + ". Each is either open to every signed-in person by design or a gap; Phase 02 confirms which.\n")

    print(f"## Front-end routes ({len(fe)})\n")
    print("Navigation visibility is a convenience, not enforcement: the API checks above are what protect data.\n")
    print("| Path | Page | Navigation line in `nav_for` | In design spec 36 |")
    print("|---|---|---|---|")
    nav_lines = nav.splitlines()
    for path, page in fe:
        hits = [k for k, l in enumerate(nav_lines) if re.search(rf"Route::{page}\b", l)]
        where = f"`main.rs:{nav_line + hits[0]}`" if hits else "not in navigation"
        norm = re.sub(r":\w+", "*", path)
        print(f"| `{path}` | {page} | {where} | {'yes' if norm in spec_paths or '*' in norm and any(re.fullmatch(norm.replace('*', '[^/]+'), p.replace('*', 'x')) for p in spec_paths) else 'NO'} |")

    print("\n## Role defaults used\n")
    for role in ROLES:
        print(f"- **{role}** ({len(DEFAULTS[role])}): {', '.join(sorted(DEFAULTS[role]))}")

    print("\n## Self-checks\n")
    print(f"- `.route(` registrations parsed: {parsed_routes} of {declared}")
    print(f"- Handlers resolved: {len(rows) - len(unresolved)} of {len(rows)}" + (f" (not found: {', '.join(unresolved)})" if unresolved else ""))
    print(f"- Permissions known: {len(PERMS)}; roles with defaults: {', '.join(sorted(DEFAULTS))}")
    print(f"- Front-end routes: {len(fe)}; spec 36 route list: {len(fixed) + len(extra)}")
    if parsed_routes != declared or unresolved or set(DEFAULTS) != set(ROLES):
        sys.exit("self-check failed: see the Self-checks section")


if __name__ == "__main__":
    main()
