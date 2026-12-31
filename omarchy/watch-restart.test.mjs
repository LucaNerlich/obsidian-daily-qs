// Watch/action process exit classification, exercised through `Model.watchExit`
// and `Model.actionExit` as used by `omarchy/BarWidget.qml`.
//
// Run: node omarchy/watch-restart.test.mjs

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const Model = vm.createContext({ console });
vm.runInContext(readFileSync(new URL("./Model.js", import.meta.url), "utf8"), Model);

function exit(overrides = {}) {
  return {
    ...Model.watchExit({
      started: true,
      deliberate: false,
      ranMs: 60000,
      binary: "bundled",
      bundledFailed: false,
      fallbackFailed: false,
      ...overrides,
    }),
  };
}

const latched = { kind: "retry", delay: 2000, bundledFailed: true, fallbackFailed: false };
const ours = { kind: "deliberate", delay: 0, bundledFailed: false, fallbackFailed: false };

test("a deliberate restart of a healthy watch does not latch or error", () => {
  assert.deepEqual(exit({ deliberate: true }), ours);
});

test("a deliberate restart within 10s does not latch either (#48)", () => {
  assert.deepEqual(exit({ deliberate: true, ranMs: 1000 }), ours);
});

test("a short-lived unexpected crash latches and retries", () => {
  assert.deepEqual(exit({ ranMs: 2000 }), latched);
  assert.deepEqual(exit({ ranMs: 1500 }), latched);
});

test("a never-started process latches, even after a deliberate restart", () => {
  assert.deepEqual(exit({ started: false }), latched);
  assert.deepEqual(exit({ started: false, deliberate: true }), latched);
});

test("an unexpected exit after a long run reports the error but does not latch", () => {
  assert.deepEqual(exit({ ranMs: 30000 }), {
    kind: "exited",
    delay: 5000,
    bundledFailed: false,
    fallbackFailed: false,
  });
});

test("the fallback binary is latched independently of the bundled one", () => {
  const out = exit({ binary: "fallback", ranMs: 1000 });
  assert.equal(out.bundledFailed, false);
  assert.equal(out.fallbackFailed, true);
});

test("failing the second candidate exhausts both", () => {
  const out = exit({ binary: "fallback", started: false, bundledFailed: true });
  assert.equal(out.kind, "exhausted");
  assert.equal(out.fallbackFailed, true);
});

test("backend failures distinguish exec errors", () => {
  assert.equal(Model.backendFailure("exec format error", "x86_64").errorCode, "exec_error");
  assert.equal(Model.backendFailure("", "x86_64").error, "Backend failed to start");
});

test("action failure latches candidates and retries once", () => {
  const base = {
    started: false,
    pending: true,
    retried: false,
    binary: "bundled",
    bundledFailed: false,
    fallbackFailed: false,
  };
  assert.deepEqual({ ...Model.actionExit({ ...base, started: true }) }, {
    kind: "done",
    bundledFailed: false,
    fallbackFailed: false,
  });
  assert.deepEqual({ ...Model.actionExit({ ...base, pending: false }) }, {
    kind: "done",
    bundledFailed: false,
    fallbackFailed: false,
  });
  const retry = Model.actionExit(base);
  assert.equal(retry.kind, "retry");
  assert.equal(retry.bundledFailed, true);
  assert.equal(retry.fallbackFailed, false);
  const exhausted = Model.actionExit({
    ...base,
    retried: true,
    binary: "fallback",
    bundledFailed: true,
  });
  assert.equal(exhausted.kind, "exhausted");
  assert.equal(exhausted.fallbackFailed, true);
  const abandon = Model.actionExit({ ...base, retried: true, binary: "bundled" });
  assert.equal(abandon.kind, "abandon");
  assert.equal(abandon.bundledFailed, true);
});

test("BarWidget applies the action exit verdict", () => {
  const src = readFileSync(new URL("./BarWidget.qml", import.meta.url), "utf8");
  for (const needle of [
    "Model.actionExit(",
    "root.actionBundledFailed = exit.bundledFailed",
    "root.actionFallbackFailed = exit.fallbackFailed",
    'if (exit.kind === "exhausted")',
    'if (exit.kind === "retry")',
    "actionProc.retried = true",
    "actionProc.command = [root.actionBinary].concat(root.pendingActionArgs)",
    "root.viewFailureSeq += 1",
  ]) {
    assert.ok(src.includes(needle), `missing: ${needle}`);
  }
  assert.match(
    src,
    /if \(exit\.kind === "retry"\) \{[\s\S]*?actionProc\.stdinEnabled = true[\s\S]*?actionProc\.running = true/,
    "the retry branch must reopen stdin before relaunching",
  );
});

test("BarWidget arms the restart intent and applies the exit verdict", () => {
  const src = readFileSync(new URL("./BarWidget.qml", import.meta.url), "utf8");
  for (const needle of [
    "if (watchProc.running) root.watchRestarting = true",
    "Model.watchExit(",
    "root.watchBundledFailed = exit.bundledFailed",
    "root.watchFallbackFailed = exit.fallbackFailed",
    'if (exit.kind === "deliberate") return',
    'root.patchStatus({ state: "error" })',
    "watchRestartTimer.interval = exit.delay",
  ]) {
    assert.ok(src.includes(needle), `missing: ${needle}`);
  }
  assert.match(src, /Model\.watchExit\([\s\S]*?\n\s*root\.watchRestarting = false/);
});
