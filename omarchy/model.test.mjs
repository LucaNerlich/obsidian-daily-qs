import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";

const Model = vm.createContext({ console });
vm.runInContext(readFileSync(new URL("./Model.js", import.meta.url), "utf8"), Model);

const parse = (obj) => Model.parseLine(JSON.stringify(obj));
// Spread into a main-realm array: the vm sandbox gives rebuilt arrays its own
// Array prototype, which strict deepEqual rejects.
const lines = (items) => [...items.map((t) => t.line)];

test("parseLine rejects garbage", () => {
  assert.equal(Model.parseLine(""), null);
  assert.equal(Model.parseLine("not-json"), null);
  assert.equal(Model.parseLine('{"state":"nope"}'), null);
});

test("parseLine ok snapshot", () => {
  const snap = parse({
    state: "ok",
    date: "2026-08-20",
    exists: true,
    openCount: 1,
    doneCount: 1,
    carryOverCount: 2,
    isToday: true,
    todos: [
      { line: 3, checked: false, text: "Ship", depth: 0 },
      { line: 4, checked: true, text: "Done", depth: 1, parentLine: 3 },
    ],
  });
  assert.equal(snap.state, "ok");
  assert.equal(snap.openCount, 1);
  assert.equal(snap.carryOverCount, 2);
  assert.equal(snap.todos.length, 2);
  assert.equal(snap.todos[0].text, "Ship");
  assert.equal(snap.date, "2026-08-20");
});

test("parseLine carries depth and parentLine", () => {
  const snap = parse({
    state: "ok",
    todos: [
      { line: 1, checked: false, text: "top", depth: 0, parentLine: null },
      { line: 2, checked: false, text: "child", depth: 1, parentLine: 1 },
      { line: 3, checked: false, text: "grand", depth: 2, parentLine: 2 },
    ],
  });
  assert.equal(snap.todos[0].depth, 0);
  assert.equal(snap.todos[0].parentLine, null);
  assert.equal(snap.todos[1].depth, 1);
  assert.equal(snap.todos[1].parentLine, 1);
  assert.equal(snap.todos[2].depth, 2);
  assert.equal(snap.todos[2].parentLine, 2);
});

test("parseLine clamps invalid depth/parentLine", () => {
  const snap = parse({
    state: "ok",
    todos: [
      { line: 1, checked: false, text: "bad-depth", depth: -3, parentLine: "x" },
      { line: 2, checked: false, text: "deep", depth: 999, parentLine: 0 },
    ],
  });
  assert.equal(snap.todos[0].depth, 0);
  assert.equal(snap.todos[0].parentLine, null);
  assert.equal(snap.todos[1].depth, 32);
  assert.equal(snap.todos[1].parentLine, null);
});

test("parseLine keeps error text with markup characters", () => {
  const snap = parse({
    state: "error",
    errorCode: "io",
    error: "failed to read /home/u/Notes & Stuff/x.md: 500 <error>",
  });
  assert.equal(snap.state, "error");
  assert.equal(
    snap.error,
    "failed to read /home/u/Notes & Stuff/x.md: 500 <error>",
  );
  assert.equal(snap.errorCode, "io");
});

test("parseLine strips only control characters from error text", () => {
  const snap = parse({ state: "error", error: "line\u0000break\u001f" });
  assert.equal(snap.error, "linebreak");
});

test("parseLine keeps todo text with markup characters", () => {
  const snap = parse({
    state: "ok",
    todos: [
      { line: 1, checked: false, text: "Team & Agile Meetings <3 -> done" },
      { line: 2, checked: false, text: "tab\tand\nnewline" },
    ],
  });
  assert.equal(snap.todos[0].text, "Team & Agile Meetings <3 -> done");
  // Control characters that would break the single-line row are stripped.
  assert.equal(snap.todos[1].text, "tabandnewline");
});

test("labelText done/total", () => {
  assert.equal(Model.labelText(null), "\u2026");
  assert.equal(
    Model.labelText({ state: "ok", exists: true, openCount: 3, doneCount: 1 }),
    "1/4",
  );
  assert.match(
    Model.tooltipText({
      state: "ok",
      exists: true,
      openCount: 2,
      doneCount: 1,
      date: "2026-08-20",
    }),
    /1\/3 done/,
  );
});

test("labelText surfaces architecture errors", () => {
  assert.equal(
    Model.labelText({ state: "error", errorCode: "bad_arch", error: "riscv64" }),
    "\u26A0 arch",
  );
  assert.equal(
    Model.labelText({ state: "error", errorCode: "exec_error", error: "exec format error" }),
    "\u26A0 arch",
  );
  assert.equal(Model.labelText({ state: "error", errorCode: "io" }), "!");
});

test("tooltipText surfaces architecture errors", () => {
  assert.match(
    Model.tooltipText({ state: "error", errorCode: "bad_arch", error: "riscv64" }),
    /unsupported architecture/,
  );
  assert.match(
    Model.tooltipText({ state: "error", errorCode: "exec_error", error: "exec format error" }),
    /backend cannot execute/,
  );
});

test("visibleTodos openOnly", () => {
  const status = {
    todos: [
      { line: 1, checked: false, text: "a" },
      { line: 2, checked: true, text: "b" },
    ],
  };
  assert.equal(Model.visibleTodos(status, false).length, 2);
  assert.equal(Model.visibleTodos(status, true).length, 1);
});

test("visibleTodos openOnly keeps ancestors of open children", () => {
  const status = {
    todos: [
      { line: 1, checked: true, text: "parent", depth: 0, parentLine: null },
      { line: 2, checked: false, text: "child", depth: 1, parentLine: 1 },
      { line: 3, checked: true, text: "sibling", depth: 0, parentLine: null },
    ],
  };
  const visible = Model.visibleTodos(status, true);
  assert.equal(visible.length, 2);
  assert.equal(visible[0].text, "parent");
  assert.equal(visible[1].text, "child");
});

test("visibleTodos openOnly walks the full ancestor chain", () => {
  const status = {
    todos: [
      { line: 1, checked: true, text: "root", depth: 0, parentLine: null },
      { line: 2, checked: true, text: "mid", depth: 1, parentLine: 1 },
      { line: 3, checked: false, text: "leaf", depth: 2, parentLine: 2 },
      { line: 4, checked: true, text: "unrelated", depth: 0, parentLine: null },
    ],
  };
  const visible = Model.visibleTodos(status, true);
  assert.deepEqual(visible.map((t) => t.text), ["root", "mid", "leaf"]);
});

test("visibleTodos search is case-insensitive and keeps ancestors", () => {
  const status = {
    todos: [
      { line: 1, checked: true, text: "Preorders", depth: 0, parentLine: null },
      { line: 2, checked: true, text: "Silent Hill Townfall", depth: 1, parentLine: 1 },
      { line: 3, checked: false, text: "Buy milk", depth: 0, parentLine: null },
    ],
  };
  const visible = Model.visibleTodos(status, false, "hill");
  assert.deepEqual(visible.map((t) => t.text), ["Preorders", "Silent Hill Townfall"]);
  assert.deepEqual(Model.visibleTodos(status, false, "HILL").length, 2);
  assert.deepEqual(Model.visibleTodos(status, false, "milk").map((t) => t.text), ["Buy milk"]);
  // Hardcode the expected lines so an in-place reorder cannot pass.
  assert.deepEqual(
    lines(Model.visibleTodos(status, false, "")),
    [1, 2, 3],
  );
});

test("normalizeSortOrder maps the alias and falls back for junk", () => {
  assert.equal(Model.normalizeSortOrder("alpha"), "alphabetical");
  for (const mode of ["newest", "openFirst", "alphabetical", "default"]) {
    assert.equal(Model.normalizeSortOrder(mode), mode);
  }
  // An unrecognised value must land on "default"; sortTodos would otherwise
  // treat it as newest-first, which is a silent reorder.
  assert.equal(Model.normalizeSortOrder("bogus"), "default");
  assert.equal(Model.normalizeSortOrder(""), "default");
  assert.equal(Model.normalizeSortOrder(null), "default");
  assert.equal(Model.normalizeSortOrder(undefined), "default");
  assert.equal(Model.normalizeSortOrder(42), "default");
});

test("visibleTodos keeps file order for a normalized unknown value", () => {
  const status = {
    todos: [
      { line: 1, checked: true, text: "b", depth: 0, parentLine: null },
      { line: 2, checked: false, text: "c", depth: 0, parentLine: null },
      { line: 3, checked: false, text: "a", depth: 0, parentLine: null },
    ],
  };
  assert.deepEqual(
    lines(Model.visibleTodos(status, false, "", Model.normalizeSortOrder("bogus"))),
    [1, 2, 3],
  );
});

test("visibleTodos combines search and openOnly", () => {
  const status = {
    todos: [
      { line: 1, checked: false, text: "parent", depth: 0, parentLine: null },
      { line: 2, checked: false, text: "child alpha", depth: 1, parentLine: 1 },
      { line: 3, checked: true, text: "done alpha", depth: 0, parentLine: null },
      { line: 4, checked: false, text: "child beta", depth: 1, parentLine: 1 },
    ],
  };
  const visible = Model.visibleTodos(status, true, "alpha");
  // openOnly hides "done alpha", but "child alpha" matches and stays.
  assert.deepEqual(visible.map((t) => t.text), ["parent", "child alpha"]);
});

test("visibleTodos sortOrder", () => {
  const status = {
    todos: [
      { line: 1, checked: true, text: "Beta", depth: 0 },
      { line: 3, checked: false, text: "ALPHA", depth: 0 },
      { line: 2, checked: false, text: "alpha", depth: 0 },
    ],
  };
  const sorted = (order) => lines(Model.visibleTodos(status, false, "", order));
  assert.deepEqual(sorted("newest"), [3, 2, 1]);
  assert.deepEqual(sorted("openFirst"), [3, 2, 1]);
  assert.deepEqual(sorted("alpha"), [2, 3, 1]);
  assert.deepEqual(sorted("default"), [1, 3, 2]);
});

test("visibleTodos newest keeps children with parents", () => {
  const status = {
    todos: [
      { line: 1, checked: false, text: "parent", depth: 0, parentLine: null },
      { line: 2, checked: false, text: "child", depth: 1, parentLine: 1 },
      { line: 3, checked: false, text: "top-new", depth: 0, parentLine: null },
    ],
  };
  assert.deepEqual(lines(Model.visibleTodos(status, false, "", "newest")), [3, 1, 2]);
});

test("visibleTodos openFirst groups unchecked before checked", () => {
  const status = {
    todos: [
      { line: 1, checked: false, text: "old-open", depth: 0 },
      { line: 2, checked: true, text: "mid-done", depth: 0 },
      { line: 3, checked: true, text: "new-done", depth: 0 },
      { line: 4, checked: false, text: "new-open", depth: 0 },
    ],
  };
  assert.deepEqual(lines(Model.visibleTodos(status, false, "", "openFirst")), [4, 1, 3, 2]);
});

test("shiftDate", () => {
  assert.equal(Model.shiftDate("2026-08-20", -1), "2026-08-19");
  assert.equal(Model.shiftDate("2026-08-20", 1), "2026-08-21");
  assert.equal(Model.shiftDate("bad", 1), "");
});

test("panel selection moves and clamps with the visible list", () => {
  let state = Model.panelState();
  state = Model.panelReduce(state, { type: "move", dy: 1, count: 0 });
  assert.equal(state.selectedIndex, -1);
  state = Model.panelReduce(state, { type: "move", dy: 1, count: 3 });
  assert.equal(state.selectedIndex, 0);
  state = Model.panelReduce(state, { type: "move", dy: 1, count: 3 });
  assert.equal(state.selectedIndex, 1);
  state = Model.panelReduce(state, { type: "move", dy: 1, count: 3 });
  assert.equal(state.selectedIndex, 2);
  state = Model.panelReduce(state, { type: "move", dy: 1, count: 3 });
  assert.equal(state.selectedIndex, 2);
  state = Model.panelReduce(state, { type: "move", dy: -10, count: 3 });
  assert.equal(state.selectedIndex, 0);
  state = Model.panelReduce(Model.panelState({ selectedIndex: 1 }), { type: "select", index: 2 });
  assert.equal(state.selectedIndex, 2);
});

test("panel clamps selection and cancels stale edit when visible todos change", () => {
  let state = Model.panelReduce(Model.panelState(), { type: "select", index: 4 });
  state = Model.panelReduce(state, { type: "startEdit", todo: { line: 9, text: "old" } });
  state = Model.panelReduce(state, {
    type: "shownChanged",
    todos: [{ line: 1, text: "a" }, { line: 2, text: "b" }],
  });
  assert.equal(state.selectedIndex, 1);
  assert.equal(state.editingLine, -1);
  assert.equal(state.editingOriginal, "");
  state = Model.panelReduce(
    Model.panelState({ selectedIndex: 1, editingLine: 2, editingOriginal: "b" }),
    {
      type: "shownChanged",
      todos: [{ line: 1, text: "a" }, { line: 2, text: "b" }],
    },
  );
  assert.equal(state.selectedIndex, 1);
  assert.equal(state.editingLine, 2);
  const empty = Model.panelReduce(state, { type: "shownChanged", todos: [] });
  assert.equal(empty.selectedIndex, -1);
  assert.equal(empty.editingLine, -1);
});

test("panel optimistic append selects the new todo and failure disarms it", () => {
  let state = Model.panelReduce(Model.panelState(), { type: "appendStarted" });
  assert.equal(state.pendingAppendCount, 1);
  state = Model.panelReduce(state, { type: "todosChanged", count: 3, sortOrder: "newest" });
  assert.equal(state.pendingAppendCount, 0);
  assert.equal(state.selectedIndex, 0);
  let appended = Model.panelReduce(Model.panelState({ selectedIndex: 0 }), {
    type: "appendStarted",
  });
  appended = Model.panelReduce(appended, {
    type: "todosChanged",
    count: 3,
    sortOrder: "default",
  });
  assert.equal(appended.selectedIndex, 2);
  const failed = Model.panelReduce(appended, { type: "viewFailed" });
  assert.equal(failed.pendingAppendCount, 0);
  const armed = Model.panelReduce(Model.panelState(), { type: "appendStarted" });
  assert.equal(Model.panelReduce(armed, { type: "viewFailed" }).pendingAppendCount, 0);
});

test("panel date/open/close reset edit and menu state", () => {
  const busy = Model.panelState({
    selectedIndex: 2,
    editingLine: 5,
    editingOriginal: "x",
    todoMenuOpen: true,
    todoMenuTodo: { line: 5, text: "x" },
  });
  for (const type of ["dateChanged", "open", "close"]) {
    const next = Model.panelReduce(busy, { type });
    assert.equal(next.editingLine, -1);
    assert.equal(next.editingOriginal, "");
    assert.equal(next.todoMenuOpen, false);
    assert.equal(next.todoMenuTodo, null);
    if (type === "close") assert.equal(next.selectedIndex, 2);
    else assert.equal(next.selectedIndex, -1);
  }
});

test("panel edit command trims and ignores unchanged/empty text", () => {
  const state = Model.panelState({ editingLine: 3, editingOriginal: "old" });
  assert.equal(Model.panelEditCommand(state, "  "), null);
  assert.equal(Model.panelEditCommand(state, " old "), null);
  const cmd = Model.panelEditCommand(state, " new ");
  assert.equal(cmd.line, 3);
  assert.equal(cmd.expectText, "old");
  assert.equal(cmd.text, "new");
  const menu = Model.panelReduce(state, { type: "openMenu", todo: { line: 3, text: "old" } });
  assert.equal(menu.todoMenuOpen, true);
  assert.equal(menu.todoMenuTodo.line, 3);
  assert.equal(Model.panelReduce(menu, { type: "closeMenu" }).todoMenuOpen, false);
});

test("emptyMessage", () => {
  assert.match(
    Model.emptyMessage({ state: "ok", exists: false, todos: [] }, false),
    /No daily note/,
  );
  assert.match(
    Model.emptyMessage({ state: "ok", exists: true, todos: [] }, false),
    /No todos/,
  );
  assert.match(
    Model.emptyMessage(
      {
        state: "ok",
        exists: true,
        todos: [{ line: 1, checked: true, text: "x" }],
      },
      true,
    ),
    /No open/,
  );
  assert.match(
    Model.emptyMessage(
      { state: "ok", exists: true, todos: [{ line: 1, checked: false, text: "x" }] },
      false,
      "zzz",
    ),
    /No todos match "zzz"/,
  );
});
