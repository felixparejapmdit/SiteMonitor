"""Route inventory for the unified integration (docs/merge/unified-integration).

Reads the API router and every route file it merges, each handler's checks,
the role defaults, `auth::guard`'s portal allowlist and the front-end routes,
and prints a Markdown inventory: every route, the checks it makes and what each
role gets by default. Re-run after any route or permission change:

    python scripts/route_inventory.py > docs/merge/unified-integration/reports/ROUTE_INVENTORY.md
    python scripts/route_inventory.py --check    # exits 1 if that file is out of date (CI)

This is static reading, not proof. Rows marked "review" need a human look.
"""
import contextlib
import difflib
import io
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "backend" / "src"
ROUTES = SRC / "routes"
INVENTORY = ROOT / "docs/merge/unified-integration/reports/ROUTE_INVENTORY.md"
SCOPE_CALLS = ["require_zone", "require_domain", "require_job", "require_visible", "require_package", "require_workspace", "Scope::load", "sees_domain", "works_in", "zone_scoped"]
GUARDED = ("signed in", "maintenance")  # layers behind `auth::guard`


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


def fn_body(t, name):
    m = re.search(rf"\bfn\s+{name}\s*[<(]", t)
    if not m:
        return None, None
    start = t.index("{", match_close(t, t.index("(", m.start()), "(", ")"))
    return t[start:match_close(t, start, "{", "}") + 1], line_of(t, m.start())


ACCESS = read(ROOT / "shared/src/access.rs")
PERMS = re.findall(r"^\s*([A-Z]\w+),", ACCESS.split("pub enum Permission {", 1)[1].split("}", 1)[0], re.M)
DEFAULTS = {}
for role, body in re.findall(r"UserRole::(\w+)\s*=>\s*&\[(.*?)\]", ACCESS.split("pub fn role_defaults", 1)[1], re.S):
    DEFAULTS.setdefault(role, set(re.findall(r"\b([A-Z]\w+)\b", body)) & set(PERMS))
# Role columns, in `UserRole::ALL` order.
ROLES = re.findall(r"UserRole::(\w+)", read(ROOT / "shared/src/labels.rs").split("pub const ALL: [UserRole;", 1)[1].split("];", 1)[0])
# Roles whose permissions `AccessOverrides::effective` always clears: nothing can be granted to them.
NO_GRANTS = set(re.findall(r"if role == UserRole::(\w+) \{\s*out\.clear\(\);", ACCESS))

AUTH = read(SRC / "auth.rs")
GUARD, _ = fn_body(AUTH, "guard")
_portal = re.search(r"user\.role == UserRole::(\w+) && !portal_route\(", GUARD)
PORTAL_ROLE = _portal.group(1) if _portal else None
PASSWORD_GATE = re.findall(r'path\.ends_with\("([^"]+)"\)', GUARD)


def portal_allowlist():
    """`auth::portal_route` as (method, path, suffix): suffix None for an exact path, else `path{id}suffix`.
    Also returns the match arms found and how many of them were understood."""
    body, _ = fn_body(AUTH, "portal_route")
    if body is None:
        return [], 0, 0
    exact = re.findall(r'\(\s*"(\w+)"\s*,\s*("[^)]*")\s*\)\s*=>\s*true', body)
    around = re.findall(r'\(\s*"(\w+)"\s*,\s*_\s*\)\s*=>\s*p\.strip_prefix\("([^"]*)"\)\.and_then\(\|\w+\|\s*\w+\.strip_suffix\("([^"]*)"\)\)', body)
    entries = [(m, p, None) for m, paths in exact for p in re.findall(r'"([^"]*)"', paths)] + around
    return entries, body.count("=>") - 1, len(exact) + len(around)  # every arm but `_ => false`


ALLOW, ALLOW_ARMS, ALLOW_PARSED = portal_allowlist()


def allows(entry, r):
    method, path, suffix = entry
    p = r["path"].removeprefix("/api")
    if method != r["method"]:
        return False
    if suffix is None:
        return p == path
    return p.startswith(path) and p.endswith(suffix) and re.fullmatch(r"\{\w+\}", p[len(path):len(p) - len(suffix)]) is not None


def routes_in(path, layer, prefix="/api"):
    """Rows for every `.route("…", get(handler)…)` in the file, and how many `.route(` calls gave rows."""
    t = read(path)
    out, parsed = [], 0
    private_at = t.find("let private") if path.name == "mod.rs" and path.parent == ROUTES else -1
    for m in re.finditer(r'\.route\(\s*"([^"]+)"', t):
        close = match_close(t, m.start() + len(".route"), "(", ")")
        args = t[m.start():close]
        lay = layer
        if private_at >= 0:
            lay = "public" if m.start() < private_at else "signed in"
        found = re.findall(r"\b(get|post|put|delete|patch)\(\s*([\w:]+)\s*\)", args)
        parsed += bool(found)
        for method, ref in found:
            out.append({"path": prefix + m.group(1), "method": method.upper(), "ref": ref, "file": path, "layer": lay})
    return out, parsed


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


def route_files(f, seen):
    """`f` and, recursively, every file whose `routes()` it merges (`.merge(x::routes())`)."""
    seen.append(f)
    for ref in re.findall(r"([\w:]+)::routes\(\)", read(f)):
        sub, _ = resolve(ref + "::routes", f)
        if sub.exists() and sub not in seen:
            route_files(sub, seen)
    return seen


def perm_list(expr, t):
    if expr.startswith("&["):
        return [p for p in re.findall(r"\b([A-Z]\w+)\b", expr) if p in PERMS]
    const = rf"const\s+{expr}\s*:\s*&\[Permission\]\s*=\s*&\[(.*?)\];"
    # Not in this file: imported from another route file (`use super::foundation::READERS`).
    c = re.search(const, t, re.S) or next((m for f in sorted(ROUTES.rglob("*.rs")) if (m := re.search(const, read(f), re.S))), None)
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
    # Shared records need any open workspace (state.rs `require_workspace(None)`); a named one is a scope check.
    if re.search(r"\.require_workspace\(\s*None\s*\)", body):
        g["any"].append(["AccessConstruction", "AccessMaintenance"])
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
    if role == PORTAL_ROLE and r["layer"] in GUARDED and not any(allows(e, r) for e in ALLOW):
        return "no (hard)"
    d = DEFAULTS[role]
    g = r["g"]
    if g["vip_hard"] and role == "VipClient":
        return "no (hard)"
    needs = g["all"] | ({"AccessMaintenance"} if r["layer"] == "maintenance" else set())
    groups = g["any"] + ([sorted(g["can"])] if guarded_by_can(g) else [])
    review = ", review" if g["roles"] or guarded_by_can(g) else ""
    if not needs <= d or not all(any(p in d for p in grp) for grp in groups):
        return ("no (hard)" if role in NO_GRANTS else "no (grantable)") + review
    return ("scoped" if g["scope"] else "yes") + review


def table(rows):
    print("| # | Method | Path | Layer | Handler | Needs | Any of | Varies with | Scope | Role code | " + " | ".join(ROLES) + " |")
    print("|---:|" + "---|" * (9 + len(ROLES)))
    for i, r in enumerate(sorted(rows, key=lambda r: (r["path"], r["method"])), 1):
        g = r["g"]
        cells = [str(i), r["method"], f"`{r['path']}`", r["layer"], r["at"], ", ".join(sorted(g["all"])) or "—",
                 " / ".join("(" + " or ".join(x) + ")" for x in g["any"]) or "—", ", ".join(sorted(g["can"])) or "—",
                 ", ".join(sorted(g["scope"])) or "—", ", ".join(sorted(g["roles"])) or "—"] + [outcome(r, role) for role in ROLES]
        print("| " + " | ".join(cells) + " |")


def in_spec(path, spec_paths):
    """`:name` is one segment and `:..name` any rest (the not-found catch-all); spec 36 writes ids as `*`."""
    rx = "".join(".+" if s.startswith(":..") else "[^/]+" if s.startswith(":") else re.escape(s) for s in re.split(r"(:(?:\.\.)?\w+)", path))
    return any(re.fullmatch(rx, p) for p in spec_paths)


def generate():
    """Prints the inventory; returns whether every self-check passed."""
    files = route_files(ROUTES / "mod.rs", [])
    rows, parsed = [], 0
    for f in files:
        rs, n = routes_in(f, "maintenance" if f.parent.name == "maint" else "signed in")
        rows += rs
        parsed += n
    # Counted in every file, so a route file the router merges but this script missed fails the check.
    declared = sum(len(re.findall(r'\.route\(\s*"', read(f))) for f in ROUTES.rglob("*.rs"))

    # Outside /api: main.rs routes (the WebSocket) and file services (uploads).
    main_src = read(SRC / "main.rs")
    other, _ = routes_in(SRC / "main.rs", "session", prefix="")
    for m in re.finditer(r'\.nest_service\(\s*"([^"]+)"', main_src):
        args = main_src[m.start():match_close(main_src, m.start() + len(".nest_service"), "(", ")")]
        other.append({"path": m.group(1) + "/…", "method": "GET", "file": SRC / "main.rs",
                      "ref": "crate::routes::uploads::authorize" if "routes::uploads::authorize" in args else None,
                      "layer": "signed in" if "auth::guard" in args else "public", "line": line_of(main_src, m.start())})

    unresolved = []
    for r in rows + other:
        if r["ref"] is None:
            r["g"], r["at"] = checks("", "", ""), f"files, `{r['file'].relative_to(ROOT).as_posix()}:{r['line']}`"
            continue
        file, name = resolve(r["ref"], r["file"])
        body, line = fn_body(read(file), name) if file.exists() else (None, None)
        if body is None:
            unresolved.append(r["ref"])
            r["g"], r["at"] = checks("", "", name), f"{r['ref']} (not found)"
            continue
        r["g"] = checks(body, read(file), name)
        r["at"] = f"`{file.relative_to(ROOT).as_posix()}:{line}`"
    handlers = [r for r in rows + other if r["ref"] is not None]
    allow_matched = sum(any(allows(e, r) for r in rows) for e in ALLOW)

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
    print("**Columns.** *Layer*: `public` (no sign-in), `signed in` (`auth::guard`), `maintenance` (also `maint::gate`: module on and `AccessMaintenance`), "
          "`session` (not behind `auth::guard`: the handler's `CurrentUser` looks the session up itself). "
          "*Needs*: permissions the handler requires (all of them); *Any of*: groups where one is enough; *Varies with*: permissions tested with `can`, which "
          "either change what is returned or, when the handler (or a helper) also refuses with `forbidden`, act as a refusal (then counted as *any of* and marked review); "
          "*Scope*: zone, domain, job or record checks; *Role code*: role comparisons (`UserRole::…`, `.role`, `is_staff`). Helpers are followed two levels deep in the same file. "
          "*Role columns* (`UserRole::ALL` order): outcome with the role's **default** permissions (overrides can grant more): `no (grantable)` means an admin can grant it, "
          "`no (hard)` means refused whatever is granted.\n")
    gates = []
    if PORTAL_ROLE:
        gates.append(f"`auth::guard` lets a **{PORTAL_ROLE}** reach only the allowlist in `auth::portal_route`: "
                     + ", ".join(f"`{m} {p}`" if s is None else f"`{m} {p}{{id}}{s}`" for m, p, s in ALLOW) + "; every other route behind the guard is `no (hard)` for them.")
    if NO_GRANTS:
        gates.append(f"`AccessOverrides::effective` clears every permission of {', '.join(sorted(NO_GRANTS))}, so nothing can be granted to them.")
    if PASSWORD_GATE:
        gates.append("While a password change is pending, `auth::guard` refuses every role everything but paths ending in " + " or ".join(f"`{p}`" for p in PASSWORD_GATE) + ".")
    if gates:
        print("**Guard rules.** " + " ".join(gates) + "\n")
    print(f"## API routes ({len(rows)} method + path pairs)\n")
    table(rows)
    open_rows = [r for r in rows if r["layer"] != "public" and not (r["g"]["all"] or r["g"]["any"] or r["g"]["roles"] or r["g"]["scope"] or guarded_by_can(r["g"]))]
    print(f"\n**Signed-in routes with no permission, role or scope check found ({len(open_rows)}):** "
          + ", ".join(f"`{r['method']} {r['path']}`" for r in sorted(open_rows, key=lambda r: r["path"])) + ". Each is either open to every signed-in person by design or a gap; Phase 02 confirms which.\n")
    mod_src = read(ROUTES / "mod.rs")
    idem = re.search(r'pub const HEADER: &str = "([^"]+)"', read(SRC / "idempotency.rs"))
    wired = re.search(r"idempotency::layer", mod_src)
    if idem and wired:
        print(f"**Repeat-safe writes.** Every signed-in API route passes through `crate::idempotency::layer` (`backend/src/routes/mod.rs:{line_of(mod_src, wired.start())}`): "
              f"a write (not GET or HEAD) carrying `{idem.group(1)}` runs once per person and key, and sending it again with the same method and path returns the first reply "
              "instead of running again (the offline queue relies on this; rules in `backend/src/idempotency.rs`).\n")

    print(f"## Other server routes ({len(other)})\n")
    print("Outside `/api`, from `backend/src/main.rs`.\n")
    table(other)

    print(f"\n## Front-end routes ({len(fe)})\n")
    print("Navigation visibility is a convenience, not enforcement: the API checks above are what protect data.\n")
    print("| Path | Page | Navigation line in `nav_for` | In design spec 36 |")
    print("|---|---|---|---|")
    nav_lines = nav.splitlines()
    for path, page in fe:
        hits = [k for k, l in enumerate(nav_lines) if re.search(rf"Route::{page}\b", l)]
        where = f"`main.rs:{nav_line + hits[0]}`" if hits else "not in navigation"
        print(f"| `{path}` | {page} | {where} | {'yes' if in_spec(path, spec_paths) else 'NO'} |")

    print("\n## Role defaults used\n")
    for role in ROLES:
        print(f"- **{role}** ({len(DEFAULTS.get(role, ()))}): {', '.join(sorted(DEFAULTS.get(role, ()))) or '—'}")

    portal_ok = PORTAL_ROLE is not None and ALLOW_PARSED == ALLOW_ARMS and allow_matched == len(ALLOW)
    print("\n## Self-checks\n")
    print(f"- Route files merged into `routes::api`: {len(files)} (" + ", ".join(f"`{f.relative_to(ROOT).as_posix()}`" for f in files) + ")")
    print(f"- `.route(` registrations parsed: {parsed} of {declared} (every `.rs` file under `backend/src/routes`)")
    print(f"- Handlers resolved: {len(handlers) - len(unresolved)} of {len(handlers)}" + (f" (not found: {', '.join(unresolved)})" if unresolved else ""))
    print(f"- Permissions known: {len(PERMS)}; roles (`UserRole::ALL`): {', '.join(ROLES)}; roles with defaults: {', '.join(sorted(DEFAULTS))}")
    print(f"- Portal allowlist (`auth::portal_route`): {ALLOW_PARSED} of {ALLOW_ARMS} arms parsed, {len(ALLOW)} entries, {allow_matched} matching a route")
    print(f"- Front-end routes: {len(fe)}; spec 36 route list: {len(fixed) + len(extra)}")
    return parsed == declared and not unresolved and set(DEFAULTS) == set(ROLES) and (portal_ok or "fn portal_route" not in AUTH)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        ok = generate()
    text = buf.getvalue()
    if "--check" not in sys.argv[1:]:
        sys.stdout.write(text)
    else:
        name = INVENTORY.relative_to(ROOT).as_posix()
        # Line endings follow the checkout, and the commit line can't name the commit that contains it.
        same = lambda s: re.sub(r"at commit `[0-9a-f]*`", "at commit `…`", s.replace("\r\n", "\n"))
        old, new = same(INVENTORY.read_text(encoding="utf-8")), same(text)
        if old != new:
            sys.stdout.writelines(list(difflib.unified_diff(old.splitlines(True), new.splitlines(True), f"{name} (committed)", "the code now", n=0))[:80])
            sys.exit(f"\n{name} is out of date. Regenerate it:\n    python scripts/route_inventory.py > {name}")
        print(f"{name} matches the code.")
    if not ok:
        sys.exit("self-check failed: see the Self-checks section")


if __name__ == "__main__":
    main()
