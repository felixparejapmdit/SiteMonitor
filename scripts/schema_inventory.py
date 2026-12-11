"""Schema inventory for the unified integration (docs/merge/unified-integration).

Reads the catalog of a scratch database the code has migrated (structure only,
no rows, in a read-only session) and prints SCHEMA_INVENTORY.md: every table
with its columns (type, nullability, default), primary and foreign keys, UNIQUE
and CHECK constraints and indexes, the enum-stored columns and their CHECKs, and
the TEXT columns no CHECK limits. Re-run after any migration:

    SCHEMA_DB_URL=postgres://user:pass@host:port/sitemonitor_scratch \
        python scripts/schema_inventory.py > docs/merge/unified-integration/reports/SCHEMA_INVENTORY.md
    python scripts/schema_inventory.py --from-json catalog.json   # from a saved result of CATALOG_SQL
    python scripts/schema_inventory.py --self-test

It reads only a database whose name ends in _e2e, _restore_drill or _scratch,
never a real installation, and never prints SCHEMA_DB_URL. psql comes from
$PSQL, else ~/tools/pgsql/bin/psql.exe, else the PATH.
"""
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from urllib.parse import parse_qsl, unquote, urlsplit

ROOT = Path(__file__).resolve().parent.parent
SAFE_SUFFIXES = ("_e2e", "_restore_drill", "_scratch")
HOME_PSQL = Path.home() / "tools" / "pgsql" / "bin" / "psql.exe"
LABEL = {"p": "primary key", "f": "foreign key", "u": "unique", "c": "check", "x": "exclusion"}

# One JSON document: the latest migration and, per table in `public`, its columns,
# constraints (with the columns each one covers) and indexes.
CATALOG_SQL = """
SELECT json_build_object(
  'migration', (SELECT max(version) FROM public.seaql_migrations),
  'tables', coalesce((SELECT json_agg(t ORDER BY t.name) FROM (
    SELECT c.relname AS name,
      coalesce((SELECT json_agg(json_build_object('name', a.attname, 'type', format_type(a.atttypid, a.atttypmod),
                                                  'nullable', NOT a.attnotnull, 'default', pg_get_expr(d.adbin, d.adrelid)) ORDER BY a.attnum)
                FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
               WHERE a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped), '[]') AS columns,
      coalesce((SELECT json_agg(json_build_object('name', k.conname, 'type', k.contype::text, 'def', pg_get_constraintdef(k.oid),
                                                  'columns', (SELECT json_agg(a.attname ORDER BY a.attnum) FROM pg_attribute a
                                                               WHERE a.attrelid = k.conrelid AND a.attnum = ANY (k.conkey))) ORDER BY k.conname)
                FROM pg_constraint k WHERE k.conrelid = c.oid AND k.contype IN ('p', 'f', 'u', 'c', 'x')), '[]') AS constraints,
      coalesce((SELECT json_agg(json_build_object('name', i.relname, 'def', pg_get_indexdef(x.indexrelid),
                                                  'constraint', EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conindid = x.indexrelid
                                                                          AND k.conrelid = c.oid AND k.contype IN ('p', 'u', 'x'))) ORDER BY i.relname)
                FROM pg_index x JOIN pg_class i ON i.oid = x.indexrelid WHERE x.indrelid = c.oid), '[]') AS indexes
      FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
     WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p')) t), '[]'))
"""


def refused(name):
    """Why this database must not be read, or None for a scratch database."""
    if not name.endswith(SAFE_SUFFIXES):
        return f'Refused: database "{name}" is not a scratch database (the name must end in {", ".join(SAFE_SUFFIXES)}). This script never reads a real installation.'
    return None


def pg_env(url):
    """The database name and the libpq variables for a postgres:// URL, which stays off psql's command line."""
    u = urlsplit(url)
    q = dict(parse_qsl(u.query))
    env = {"PGDATABASE": unquote(u.path.lstrip("/")), "PGOPTIONS": "-c default_transaction_read_only=on",
           "PGAPPNAME": "schema_inventory", "PGCLIENTENCODING": "UTF8"}
    for var, value in (("PGHOST", q.get("host") or u.hostname), ("PGPORT", q.get("port") or u.port), ("PGUSER", q.get("user") or u.username),
                       ("PGPASSWORD", q.get("password") or u.password), ("PGSSLMODE", q.get("sslmode"))):
        if value:
            env[var] = unquote(str(value))
    return env["PGDATABASE"], env


def catalog_from_db():
    url = os.environ.get("SCHEMA_DB_URL")
    if not url:
        sys.exit("Set SCHEMA_DB_URL to a scratch database the code has migrated (name ending in " + ", ".join(SAFE_SUFFIXES) + ").")
    name, env = pg_env(url)
    if refused(name):
        sys.exit(refused(name))
    psql = os.environ.get("PSQL") or (str(HOME_PSQL) if HOME_PSQL.exists() else shutil.which("psql"))
    if not psql:
        sys.exit("psql not found: set PSQL to its path.")
    # Only the URL decides the database: an inherited PGSERVICE could name another one.
    inherited = {k: v for k, v in os.environ.items() if not k.upper().startswith("PG")}
    run = subprocess.run([psql, "-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-c", CATALOG_SQL],
                         env={**inherited, **env}, capture_output=True, text=True, encoding="utf-8")
    if run.returncode:
        sys.exit(f"psql could not read the catalog (is the database migrated?): {run.stderr.strip()}")
    return json.loads(run.stdout)


def registry():
    """(table, column) of every column stored as an enum name, from `enum_checks::columns()`."""
    body = (ROOT / "backend/src/enum_checks.rs").read_text(encoding="utf-8").split("pub fn columns()", 1)[1]
    return re.findall(r'\(\s*"(\w+)",\s*"(\w+)",\s*variants!', body)


def render(cat, enum_cols, commit):
    tables = cat["tables"]
    by = {t["name"]: t for t in tables}
    checks = lambda t: [k for k in t["constraints"] if k["type"] == "c"]
    out = []
    p = out.append
    p("# Schema inventory (generated)\n")
    p(f"Read by `scripts/schema_inventory.py` from the catalog of a scratch database the code migrated (structure only, no rows; read-only session) "
      f"at commit `{commit}`, migration `{cat['migration']}`: **{len(tables)} tables, {sum(len(t['columns']) for t in tables)} columns**. "
      "This is the schema the code builds; a running installation has it once it restarts on this code. "
      "Enum-stored columns come from `backend/src/enum_checks.rs` (`columns()`, the list the CHECKs are built from).\n")

    p("## Columns stored as Rust enum names (`convert::try_dec`: a list skips a row with an unknown value, a single read answers 500)\n")
    p("| Table | Column | CHECK in the database |")
    p("|---|---|---|")
    missing = 0
    for table, col in sorted(enum_cols):
        t = by.get(table)
        defs = [k["def"] for k in checks(t) if k["columns"] == [col]] if t and any(c["name"] == col for c in t["columns"]) else None
        missing += not defs
        cell = "**not in the database**" if defs is None else "; ".join(f"yes: `{d}`" for d in defs) or "**none**"
        p(f"| `{table}` | `{col}` | {cell} |")
    p("\n" + (f"{missing} of {len(enum_cols)} enum-stored columns have no CHECK: one unexpected value in any of them (from an import, a restore "
               "or a merge) makes every read that converts the row panic.\n" if missing else f"All {len(enum_cols)} enum-stored columns have a CHECK.\n"))

    p("## Workspace-limited CHECKs\n")
    ws = [f"- `{t['name']}`: `{k['def']}`" for t in tables for k in checks(t) if "'Construction'::text" in k["def"] and "'Maintenance'::text" in k["def"]]
    p("\n".join(ws or ["None."]) + "\n")

    p("## Tables\n")
    p("| Table | Columns | Primary key | Foreign keys | Unique | CHECKs | Indexes |")
    p("|---|---:|---|---:|---:|---:|---:|")
    for t in tables:
        kinds = [k["type"] for k in t["constraints"]]
        pk = next((k["def"].removeprefix("PRIMARY KEY ") for k in t["constraints"] if k["type"] == "p"), "—")
        p(f"| `{t['name']}` | {len(t['columns'])} | {pk} | {kinds.count('f')} | {kinds.count('u')} | {kinds.count('c')} | {len(t['indexes'])} |")

    free = [(t["name"], [c["name"] for c in t["columns"] if c["type"] == "text" and not any(c["name"] in (k["columns"] or []) for k in checks(t))]) for t in tables]
    free = [(name, cols) for name, cols in free if cols]
    p(f"\n## TEXT columns without a CHECK ({sum(len(cols) for _, cols in free)})\n")
    p("Free text by design, or a list of values the database does not enforce: review before relying on what they hold.\n")
    p("\n".join(f"- `{name}`: " + ", ".join(f"`{c}`" for c in cols) for name, cols in free) + "\n")

    p("## Columns and constraints per table\n")
    for t in tables:
        p(f"### `{t['name']}`\n")
        p(", ".join(f"`{c['name']}` {c['type']}" + (" (null)" if c["nullable"] else "") + (f" default `{c['default']}`" if c["default"] is not None else "")
                    for c in t["columns"]) + "\n")
        # Indexes behind a primary key or UNIQUE constraint are listed as that constraint.
        lines = sorted(f"- {LABEL[k['type']]}: `{k['def']}`" for k in t["constraints"]) + [f"- index: `{i['def']}`" for i in t["indexes"] if not i["constraint"]]
        p("\n".join(lines) + "\n")
    return "\n".join(out)


FIXTURE = {
    "migration": "m20990101_000001_fixture",
    "tables": [
        {"name": "things",
         "columns": [{"name": "id", "type": "uuid", "nullable": False, "default": None},
                     {"name": "kind", "type": "text", "nullable": False, "default": "'A'::text"},
                     {"name": "note", "type": "text", "nullable": True, "default": None},
                     {"name": "owner_id", "type": "uuid", "nullable": True, "default": None},
                     {"name": "domain", "type": "text", "nullable": True, "default": None}],
         "constraints": [{"name": "things_pkey", "type": "p", "def": "PRIMARY KEY (id)", "columns": ["id"]},
                         {"name": "things_kind_valid", "type": "c", "def": "CHECK ((kind = ANY (ARRAY['A'::text, 'B'::text])))", "columns": ["kind"]},
                         {"name": "things_domain_check", "type": "c", "def": "CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))", "columns": ["domain"]},
                         {"name": "things_owner_id_fkey", "type": "f", "def": "FOREIGN KEY (owner_id) REFERENCES users(id) ON DELETE SET NULL", "columns": ["owner_id"]}],
         "indexes": [{"name": "things_owner_idx", "def": "CREATE INDEX things_owner_idx ON public.things USING btree (owner_id)", "constraint": False},
                     {"name": "things_pkey", "def": "CREATE UNIQUE INDEX things_pkey ON public.things USING btree (id)", "constraint": True}]},
        {"name": "users",
         "columns": [{"name": "id", "type": "uuid", "nullable": False, "default": "gen_random_uuid()"},
                     {"name": "role", "type": "text", "nullable": False, "default": None}],
         "constraints": [{"name": "users_pkey", "type": "p", "def": "PRIMARY KEY (id)", "columns": ["id"]}],
         "indexes": [{"name": "users_pkey", "def": "CREATE UNIQUE INDEX users_pkey ON public.users USING btree (id)", "constraint": True}]},
    ],
}


def self_test():
    md = render(FIXTURE, [("things", "kind"), ("users", "role"), ("gone", "x")], "abc1234")
    for want in ["migration `m20990101_000001_fixture`: **2 tables, 7 columns**",
                 "| `things` | `kind` | yes: `CHECK ((kind = ANY (ARRAY['A'::text, 'B'::text])))` |",
                 "| `users` | `role` | **none** |", "| `gone` | `x` | **not in the database** |",
                 "2 of 3 enum-stored columns have no CHECK",
                 "- `things`: `CHECK ((domain = ANY (ARRAY['Construction'::text, 'Maintenance'::text])))`",
                 "| `things` | 5 | (id) | 1 | 0 | 2 | 2 |", "| `users` | 2 | (id) | 0 | 0 | 0 | 1 |",
                 "## TEXT columns without a CHECK (2)\n", "- `things`: `note`\n", "- `users`: `role`\n",
                 "`id` uuid, `kind` text default `'A'::text`, `note` text (null), `owner_id` uuid (null), `domain` text (null)",
                 "`id` uuid default `gen_random_uuid()`, `role` text",
                 "- check: `CHECK ((domain", "- foreign key: `FOREIGN KEY (owner_id) REFERENCES users(id) ON DELETE SET NULL`\n- primary key: `PRIMARY KEY (id)`\n- index: `CREATE INDEX things_owner_idx"]:
        assert want in md, f"self-test: missing {want!r}"
    assert "CREATE UNIQUE INDEX things_pkey" not in md, "an index behind a constraint is listed as the constraint"
    assert "All 1 enum-stored columns have a CHECK." in render(FIXTURE, [("things", "kind")], "x")
    for name in ("sitemonitor_e2e", "x_restore_drill", "sitemonitor_scratch"):
        assert refused(name) is None, name
    for name in ("sitemonitor", "", "sitemonitor_e2e_old", "e2e", "live_scratch2"):
        assert refused(name), name
    name, env = pg_env("postgres://site%20user:p%40ss@127.0.0.1:54329/sitemonitor_scratch?sslmode=disable")
    assert name == "sitemonitor_scratch" and env["PGDATABASE"] == name
    assert (env["PGHOST"], env["PGPORT"], env["PGUSER"], env["PGPASSWORD"], env["PGSSLMODE"]) == ("127.0.0.1", "54329", "site user", "p@ss", "disable"), env
    assert "default_transaction_read_only=on" in env["PGOPTIONS"]
    assert pg_env("postgres://localhost/sitemonitor")[0] == "sitemonitor" and refused("sitemonitor")
    enum_cols = registry()
    assert enum_cols and all(re.fullmatch(r"\w+", t) and re.fullmatch(r"\w+", c) for t, c in enum_cols), "enum_checks.rs columns() not understood"


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    args = sys.argv[1:]
    if args == ["--self-test"]:
        self_test()
        print("schema_inventory self-test passed")
        return
    if len(args) == 2 and args[0] == "--from-json":
        cat = json.loads(Path(args[1]).read_text(encoding="utf-8"))
    elif not args:
        cat = catalog_from_db()
    else:
        sys.exit(__doc__)
    commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    sys.stdout.write(render(cat, registry(), commit))


if __name__ == "__main__":
    main()
