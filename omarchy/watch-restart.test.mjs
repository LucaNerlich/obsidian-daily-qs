// Watch-process exit classification, exercised through the `Model.watchExit`
// that `omarchy/BarWidget.qml` calls.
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
