import { mkdirSync, mkdtempSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { checkEnv } from "../guard";

// The guard playwright.config.ts runs before anything else (R-05, D-10). Pure: no page, no server.
// These roots never exist, so their paths are only resolved, never looked up.
const WIN = "Z:\\no-such-sitemonitor";
const NIX = "/no-such-sitemonitor/root";

// What the Windows test runner sets (relative to the project folder).
const runner = {
  DATABASE_URL: "postgres://sitemonitor:secret@localhost:54329/sitemonitor_e2e",
  PORT: "8738",
  SITEMONITOR_PORT: "8738",
  STATIC_DIR: "target\\e2e-backend\\dx\\frontend\\release\\web\\public",
  UPLOAD_DIR: "data/e2e/uploads",
  DATA_KEY_FILE: "data/e2e/keys/personnel.key",
  CARGO_TARGET_DIR: "target\\e2e-backend",
};
// What .github/workflows/e2e.yml sets.
const ci = {
  DATABASE_URL: "postgres://sitemonitor:ci-e2e@127.0.0.1:5432/sitemonitor_e2e",
  PORT: "8738",
  SITEMONITOR_PORT: "8738",
  CARGO_TARGET_DIR: `${NIX}/target/e2e-backend`,
  STATIC_DIR: `${NIX}/target/e2e-backend/dx/frontend/release/web/public`,
  UPLOAD_DIR: "data/e2e/uploads",
  DATA_KEY_FILE: "data/e2e/keys/personnel.key",
};

test("the test runner's and CI's settings pass", () => {
  expect(checkEnv(runner, WIN, "win32")).toEqual([]);
  expect(checkEnv(ci, NIX, "linux")).toEqual([]);
  expect(checkEnv({ ...runner, DATABASE_URL: `${runner.DATABASE_URL}?dbname=other_e2e` }, WIN, "win32")).toEqual([]);
});

test("with nothing set, every rule refuses", () => {
  const problems = checkEnv({}, WIN, "win32");
  for (const name of ["PORT", "DATABASE_URL", "STATIC_DIR", "UPLOAD_DIR", "DATA_KEY_FILE", "CARGO_TARGET_DIR"]) {
    expect(problems.filter((p) => p.startsWith(name)), name).toHaveLength(1);
  }
  expect(problems).toHaveLength(6);
});

// [what is wrong, the change to the runner's settings, the setting the refusal names]
const refusals: [string, Record<string, string | undefined>, string][] = [
  ["the live port", { PORT: "8737", SITEMONITOR_PORT: "8737" }, "PORT"],
  ["the server and the tests on different ports", { PORT: "8739" }, "PORT"],
  ["PORT not set (the server would take 8737)", { PORT: undefined }, "PORT"],
  ["a port that isn't a number (the server would take 8737)", { PORT: "e2e", SITEMONITOR_PORT: "e2e" }, "PORT"],
  ["a database not named *_e2e", { DATABASE_URL: "postgres://u:p@localhost:54329/sitemonitor" }, "DATABASE_URL"],
  ["_e2e only in the query string", { DATABASE_URL: "postgres://u:p@localhost/sitemonitor?app=x_e2e" }, "DATABASE_URL"],
  ["a dbname parameter naming the live database (the server connects there)", { DATABASE_URL: "postgres://u:p@localhost:54329/sitemonitor_e2e?dbname=sitemonitor" }, "DATABASE_URL"],
  ["DATABASE_URL not set", { DATABASE_URL: undefined }, "DATABASE_URL"],
  ["STATIC_DIR not set", { STATIC_DIR: undefined }, "STATIC_DIR"],
  ["STATIC_DIR on the live web app", { STATIC_DIR: "target/dx/frontend/release/web/public" }, "STATIC_DIR"],
  ["STATIC_DIR on the live web app, absolute and in other case", { STATIC_DIR: `${WIN}\\TARGET\\dx\\Frontend\\release\\web\\public\\` }, "STATIC_DIR"],
  ["UPLOAD_DIR not set (the server would use data/uploads)", { UPLOAD_DIR: undefined }, "UPLOAD_DIR"],
  ["UPLOAD_DIR on the live uploads", { UPLOAD_DIR: "data/uploads" }, "UPLOAD_DIR"],
  ["UPLOAD_DIR inside the live uploads", { UPLOAD_DIR: "data\\uploads\\e2e" }, "UPLOAD_DIR"],
  ["UPLOAD_DIR around the live data (a restore swaps the whole folder)", { UPLOAD_DIR: "data" }, "UPLOAD_DIR"],
  ["UPLOAD_DIR inside the live keys", { UPLOAD_DIR: "data/keys/uploads" }, "UPLOAD_DIR"],
  ["UPLOAD_DIR directly under data, beside the live setup code", { UPLOAD_DIR: "data/e2e-uploads" }, "UPLOAD_DIR"],
  ["UPLOAD_DIR reaching the live uploads through ..", { UPLOAD_DIR: "data/e2e/../uploads" }, "UPLOAD_DIR"],
  ["DATA_KEY_FILE not set (the server would use data/keys/personnel.key)", { DATA_KEY_FILE: undefined }, "DATA_KEY_FILE"],
  ["DATA_KEY_FILE on the live key", { DATA_KEY_FILE: "data/keys/personnel.key" }, "DATA_KEY_FILE"],
  ["DATA_KEY_FILE on the live key, absolute and in other case", { DATA_KEY_FILE: `${WIN}\\Data\\Keys\\Personnel.key` }, "DATA_KEY_FILE"],
  ["DATA_KEY_FILE inside the live uploads", { DATA_KEY_FILE: "data/uploads/personnel.key" }, "DATA_KEY_FILE"],
  ["CARGO_TARGET_DIR not set (the build would relink target/release)", { CARGO_TARGET_DIR: undefined }, "CARGO_TARGET_DIR"],
  ["CARGO_TARGET_DIR on the default target", { CARGO_TARGET_DIR: "target" }, "CARGO_TARGET_DIR"],
  ["CARGO_TARGET_DIR on the default target, written .\\Target\\", { CARGO_TARGET_DIR: ".\\Target\\" }, "CARGO_TARGET_DIR"],
];
for (const [what, change, name] of refusals) {
  test(`refuses ${what}`, () => {
    const problems = checkEnv({ ...runner, ...change }, WIN, "win32");
    expect(problems).toHaveLength(1);
    expect(problems[0]).toContain(name);
  });
}

test("the password in DATABASE_URL never appears in a refusal", () => {
  for (const url of ["postgres://u:hunter2@localhost/sitemonitor", "postgres://u:hunter2@localhost:5432"]) {
    expect(checkEnv({ ...runner, DATABASE_URL: url }, WIN, "win32").join(" ")).not.toContain("hunter2");
  }
});

test("letter case matters on Linux only", () => {
  // "Data/", not "data/": a folder directly in the live data/ is refused on every system (beside the setup code).
  expect(checkEnv({ ...ci, UPLOAD_DIR: "Data/uploads" }, NIX, "linux")).toEqual([]);
  expect(checkEnv({ ...runner, UPLOAD_DIR: "Data/uploads" }, WIN, "win32")).toHaveLength(1);
});

test("a link to the live uploads is followed, even to a folder not made yet", () => {
  const root = mkdtempSync(join(tmpdir(), "sitemonitor-guard-"));
  try {
    mkdirSync(join(root, "data", "uploads"), { recursive: true });
    // A junction on Windows (no administrator rights needed), a symbolic link elsewhere.
    symlinkSync(join(root, "data", "uploads"), join(root, "photos-link"), "junction");
    const env = { ...ci, CARGO_TARGET_DIR: "target/e2e-backend", STATIC_DIR: "target/e2e-backend/dx/frontend/release/web/public" };
    expect(checkEnv(env, root, process.platform)).toEqual([]);
    for (const uploads of ["photos-link", "photos-link/new/folder"]) {
      const problems = checkEnv({ ...env, UPLOAD_DIR: uploads }, root, process.platform);
      expect(problems, uploads).toHaveLength(1);
      expect(problems[0]).toContain("UPLOAD_DIR");
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
