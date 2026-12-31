// Guard for the widget's process arguments (#102).
//
// QML has no test runtime here or in CI (`qmllint` is not installed and there
// is no QML job), so this checks the launch wiring the marketplace review
// blocked on: nothing private — the absolute vault path, the archive pattern,
// todo text — may reach a spawned process's argv, where any local user can
// read it from /proc/<pid>/cmdline.
//
// The payload and argv construction now lives in Model.launchSpec, so the
// tests exercise the real launch specs instead of matching inline QML.
//
// Run: node omarchy/widget-argv.test.mjs

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const barSrc = readFileSync(new URL("./BarWidget.qml", import.meta.url), "utf8");
const Model = vm.createContext({ console });
vm.runInContext(readFileSync(new URL("./Model.js", import.meta.url), "utf8"), Model);

function includes(needle, why) {
  assert.ok(barSrc.includes(needle), `${why}\n  missing: ${needle}`);
}

function excludes(needle, why) {
  assert.ok(!barSrc.includes(needle), `${why}\n  found: ${needle}`);
}

test("the vault path and archive pattern never reach argv", () => {
  excludes('"--vault"', "the backend must not be launched with --vault from the widget");
  excludes(
    '"--archive-folder"',
    "the archive pattern rides the payload; argv stays free of settings paths",
  );
  excludes("vaultArgs", "the argv helper for the vault root must stay gone");
  excludes("withVault", "the argv helper for the vault root must stay gone");
});

test("launchSpec keeps private fields in stdin and never in argv", () => {
  const settings = { vault: "/home/u/Private Vault", archiveFolder: "dailies/_archive/YYYY" };
  const fields = { text: "private todo", expectText: "old private todo" };
  const action = Model.launchSpec(
    ["edit", "--date", "2026-10-15", "--line", "3"],
    fields,
    settings,
  );
  assert.deepEqual(action.args, ["edit", "--date", "2026-10-15", "--line", "3", "--stdin"]);
  assert.ok(
    action.args.every(
      (arg) =>
        !arg.includes("Private Vault") &&
        !arg.includes("private todo") &&
        !arg.includes("_archive"),
    ),
    `private data leaked into argv: ${JSON.stringify(action.args)}`,
  );
  const payload = JSON.parse(action.stdin);
  assert.equal(payload.vault, settings.vault);
  assert.equal(payload.archiveFolder, settings.archiveFolder);
  assert.equal(payload.text, fields.text);
  assert.equal(payload.expectText, fields.expectText);

  // Commands without todo fields still carry the vault settings.
  const week = Model.launchSpec(["week", "--date", "2026-10-15"], null, settings);
  assert.deepEqual(week.args, ["week", "--date", "2026-10-15", "--stdin"]);
  const weekPayload = JSON.parse(week.stdin);
  assert.equal(weekPayload.vault, settings.vault);
  assert.equal(weekPayload.archiveFolder, settings.archiveFolder);
  assert.equal(weekPayload.text, undefined);

  // Empty settings stay out of the payload.
  const plain = Model.launchSpec(["status"], null, { vault: "", archiveFolder: "" });
  assert.deepEqual(JSON.parse(plain.stdin), {});
});

test("every backend launch enables stdin, writes the payload and closes it", () => {
  assert.equal(
    (barSrc.match(/root\.backendLaunch\(/g) || []).length,
    3,
    "action, week and watch launches must all build specs through root.backendLaunch",
  );
  assert.ok(
    barSrc.includes("Model.launchSpec(args, fields, root.launchSettings())"),
    "backendLaunch must always pass the vault/archive launch settings",
  );
  assert.equal(
    (barSrc.match(/"--stdin"/g) || []).length,
    0,
    "--stdin is appended by launchSpec, not per call site",
  );

  includes("actionProc.stdinEnabled = true", "runAction must open stdin before start");
  includes(
    "actionProc.write(root.pendingActionStdin)",
    "the action payload must be written after start",
  );

  includes("weekProc.stdinEnabled = true", "the week launch must open stdin");
  includes(
    "weekProc.write(root.pendingWeekStdin)",
    "the week payload must be written after start",
  );

  includes("watchProc.stdinEnabled = true", "the watch launch must open stdin");
  includes(
    "watchProc.write(root.pendingWatchStdin)",
    "the watch payload must be written after start",
  );

  for (const proc of ["actionProc", "weekProc", "watchProc"]) {
    includes(`${proc}.stdinEnabled = false`, `${proc} must close stdin after writing the payload`);
  }
});

test("the one argv carry (saving the setting) stays explicit", () => {
  // omarchy's settings CLI takes the value as an argument (bin/omarchy-bar has
  // no stdin channel); the widget keeps it for the user-initiated save from
  // the setup state only. Anything else that spawns the backend must not.
  includes(
    '["omarchy", "bar", "set", "luca.obsidian-daily", "vaultPath", expanded]',
    "the settings save must be the only place the path is passed as an argument",
  );
});

test("every action Panel forwards exists on BarWidget", () => {
  const panel = readFileSync(new URL("./Panel.qml", import.meta.url), "utf8");
  const names = [...panel.matchAll(/root\.(?:call|todoAction|navigate)\("(\w+)"/g)].map((m) => m[1]);
  assert.ok(names.length > 0, "no forwarded actions found in Panel.qml");
  for (const name of names) includes(`function ${name}(`, `Panel.qml forwards to ${name}`);
});
