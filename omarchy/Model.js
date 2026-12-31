// Pure parsing/formatting shared by BarWidget.qml and Panel.qml.

function parseObject(line) {
  var text = String(line || "").trim();
  if (text === "") return null;
  var parsed;
  try {
    parsed = JSON.parse(text);
  } catch (e) {
    return null;
  }
  return parsed !== null && typeof parsed === "object" ? parsed : null;
}

function count(value, fallback) {
  return typeof value === "number" && isFinite(value) ? Math.max(0, Math.floor(value)) : fallback;
}

/** A snapshot with every field present; `fields` override the defaults. */
function snapshot(fields) {
  return Object.assign({
    state: "ok",
    date: "",
    exists: false,
    openCount: 0,
    doneCount: 0,
    todos: [],
    carryOverCount: 0,
    isToday: true,
    templateName: "",
    errorCode: "",
    error: ""
  }, fields);
}

/**
 * Parse a JSON status line into a normalized snapshot object.
 * @param {*} line - The input containing a JSON-encoded snapshot.
 * @return {Object|null} Normalized snapshot, or null for invalid input.
 */
function parseLine(line) {
  var parsed = parseObject(line);
  if (!parsed) return null;

  var state = String(parsed.state || "");
  if (state !== "ok" && state !== "error") return null;

  if (state === "error") {
    return snapshot({
      state: "error",
      isToday: false,
      errorCode: safeTodoText(parsed.errorCode) || "io",
      error: safeTodoText(parsed.error)
    });
  }

  var todos = [];
  if (Array.isArray(parsed.todos)) {
    for (var i = 0; i < parsed.todos.length; i++) {
      var item = parsed.todos[i];
      if (!item || typeof item !== "object") continue;
      var lineNo = Number(item.line);
      if (!isFinite(lineNo) || lineNo < 1) continue;
      var depth = Number(item.depth);
      if (!isFinite(depth) || depth < 0) depth = 0;
      var parentLine = null;
      if (typeof item.parentLine === "number" && isFinite(item.parentLine) && item.parentLine >= 1)
        parentLine = Math.floor(item.parentLine);
      todos.push({
        line: Math.floor(lineNo),
        checked: item.checked === true,
        text: safeTodoText(item.text),
        depth: Math.min(32, Math.floor(depth)),
        parentLine: parentLine
      });
    }
  }

  var done = todos.filter(function(t) { return t.checked; }).length;
  return snapshot({
    date: safeTodoText(parsed.date),
    exists: parsed.exists === true,
    openCount: count(parsed.openCount, todos.length - done),
    doneCount: count(parsed.doneCount, done),
    todos: todos,
    carryOverCount: count(parsed.carryOverCount, 0),
    isToday: parsed.isToday === true,
    templateName: safeTodoText(parsed.templateName)
  });
}

/** Parse `week` command JSON. */
function parseWeekLine(line) {
  var parsed = parseObject(line);
  if (!parsed) return null;
  if (String(parsed.state || "") === "error") {
    return { state: "error", days: [], error: safeTodoText(parsed.error) };
  }
  var days = [];
  if (Array.isArray(parsed.days)) {
    for (var i = 0; i < parsed.days.length; i++) {
      var d = parsed.days[i];
      if (!d || typeof d !== "object") continue;
      days.push({
        date: safeTodoText(d.date),
        openCount: Math.max(0, Math.floor(Number(d.openCount) || 0)),
        doneCount: Math.max(0, Math.floor(Number(d.doneCount) || 0)),
        exists: d.exists === true,
        isToday: d.isToday === true
      });
    }
  }
  return { state: "ok", days: days, error: "" };
}

function safeTodoText(value) {
  if (typeof value !== "string") return "";
  return value.replace(/[\u0000-\u001f\u007f]/g, "");
}

function expandPath(path, home) {
  var value = String(path || "").trim();
  var homePath = String(home || "").trim();
  if (value === "") return "";
  if (value === "~") return homePath;
  if (value.indexOf("~/") === 0) return homePath + value.substring(1);
  if (value.indexOf("$HOME/") === 0) return homePath + value.substring(5);
  if (value.charAt(0) !== "/" && homePath !== "") return homePath + "/" + value;
  return value;
}

function labelText(status) {
  if (!status) return "\u2026";
  if (status.state === "error") {
    var code = String(status.errorCode || "");
    if (code === "bad_arch" || code === "exec_error") return "\u26A0 arch";
    return "!";
  }
  if (!status.exists) return "\u00B7";
  var total = status.doneCount + status.openCount;
  return String(status.doneCount) + "/" + String(total);
}

function progressRatio(status) {
  if (!status || status.state !== "ok" || !status.exists) return 0;
  var total = status.doneCount + status.openCount;
  if (total <= 0) return 1;
  return status.doneCount / total;
}

function shouldConceal(status, hideWhenDone, hideWhenEmpty) {
  if (!status || status.state === "error") return false;
  if (hideWhenEmpty && (!status.exists || (status.openCount + status.doneCount) === 0))
    return true;
  if (hideWhenDone && status.exists && status.openCount === 0 && status.doneCount > 0)
    return true;
  return false;
}

function tooltipText(status) {
  if (!status) return "Obsidian Daily";
  if (status.state === "error") {
    var suffix = status.error || "error";
    var code = String(status.errorCode || "");
    if (code === "bad_arch") suffix = "unsupported architecture: " + suffix;
    else if (code === "exec_error") suffix = "backend cannot execute: " + suffix;
    return "Obsidian Daily — " + suffix;
  }
  var date = status.date || "today";
  if (!status.exists) return "Obsidian Daily — no note for " + date;
  return "Obsidian Daily — " + status.doneCount + "/" + (status.doneCount + status.openCount)
    + " done (" + date + ")";
}

function metaLine(status) {
  if (!status) return "";
  if (status.state === "error") return status.error || "Error";
  if (!status.exists) {
    if (status.templateName)
      return "No daily note yet · template " + status.templateName;
    return "No daily note yet";
  }
  return status.doneCount + "/" + (status.doneCount + status.openCount)
    + " done · " + status.openCount + " open";
}

function emptyMessage(status, openOnly, query) {
  if (!status) return "Loading…";
  if (status.state === "error") return status.error || "Unable to read vault";
  if (!status.exists) {
    if (status.templateName)
      return "No daily note for this day. Add a todo to create it from template "
        + status.templateName + ".";
    return "No daily note for this day. Add a todo to create it.";
  }
  if (!status.todos || status.todos.length === 0) return "No todos in this note.";
  var q = String(query || "").trim();
  if (q !== "") return "No todos match \"" + q + "\".";
  if (openOnly) {
    var open = status.todos.filter(function(t) { return !t.checked; });
    if (open.length === 0) return "No open todos.";
  }
  return "";
}

function isVaultSetupError(status) {
  if (!status || status.state !== "error") return false;
  var code = String(status.errorCode || "");
  return code === "missing_vault" || code === "bad_vault";
}

/**
 * Normalize a configured sort order to one of the four supported modes.
 * @param {*} value - The raw setting.
 * @return {string} "default" | "newest" | "openFirst" | "alphabetical".
 */
function normalizeSortOrder(value) {
  var s = String(value === undefined || value === null ? "" : value).trim();
  if (s === "alpha") return "alphabetical";
  if (s === "newest" || s === "openFirst" || s === "alphabetical" || s === "default") return s;
  return "default";
}

function sortTodos(items, sortOrder) {
  if (!Array.isArray(items) || items.length <= 1) return items;
  if (!sortOrder || sortOrder === "default") return items;

  var topLevel = [];
  var childrenMap = {};
  var itemMap = {};

  for (var i = 0; i < items.length; i++) {
    var it = items[i];
    itemMap[it.line] = it;
    childrenMap[it.line] = [];
  }

  for (var j = 0; j < items.length; j++) {
    var item = items[j];
    if (item.parentLine && itemMap[item.parentLine]) {
      childrenMap[item.parentLine].push(item);
    } else {
      topLevel.push(item);
    }
  }

  function compareTodos(a, b) {
    if (sortOrder === "alpha" || sortOrder === "alphabetical") {
      var at = String(a.text || "").toLowerCase();
      var bt = String(b.text || "").toLowerCase();
      if (at < bt) return -1;
      if (at > bt) return 1;
      return a.line - b.line;
    }
    if (sortOrder === "openFirst") {
      if (a.checked !== b.checked) return a.checked ? 1 : -1;
    }
    return b.line - a.line;
  }

  topLevel.sort(compareTodos);

  var result = [];
  function appendNode(node) {
    result.push(node);
    var kids = childrenMap[node.line] || [];
    kids.sort(compareTodos);
    for (var k = 0; k < kids.length; k++) {
      appendNode(kids[k]);
    }
  }

  for (var t = 0; t < topLevel.length; t++) {
    appendNode(topLevel[t]);
  }

  return result;
}

function visibleTodos(status, openOnly, query, sortOrder) {
  if (!status || !status.todos) return [];

  var todos = status.todos;
  var q = String(query || "").trim().toLowerCase();
  var filtered = todos;
  if (openOnly || q !== "") {
    var byLine = {};
    for (var i = 0; i < todos.length; i++) byLine[todos[i].line] = todos[i];

    var keep = {};
    function keepChain(line) {
      while (line && byLine[line]) {
        if (keep[line] === true) return;
        keep[line] = true;
        line = byLine[line].parentLine;
      }
    }

    for (var j = 0; j < todos.length; j++) {
      var todo = todos[j];
      if (openOnly && todo.checked) continue;
      if (q !== "" && todo.text.toLowerCase().indexOf(q) === -1) continue;
      keepChain(todo.line);
    }

    filtered = todos.filter(function(t) { return keep[t.line] === true; });
  }

  return sortTodos(filtered, sortOrder);
}

function parseIsoDate(dateStr) {
  var m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(dateStr || ""));
  if (!m) return null;
  var d = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3])));
  return isNaN(d.getTime()) ? null : d;
}

function isoDate(y, mo, day) {
  return y + "-" + (mo < 10 ? "0" : "") + mo + "-" + (day < 10 ? "0" : "") + day;
}

function shiftDate(dateStr, deltaDays) {
  var d = parseIsoDate(dateStr);
  if (!d) return "";
  d.setUTCDate(d.getUTCDate() + Number(deltaDays));
  return isoDate(d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate());
}

function todayIso() {
  var d = new Date();
  return isoDate(d.getFullYear(), d.getMonth() + 1, d.getDate());
}

function weekdayShort(dateStr) {
  var d = parseIsoDate(dateStr);
  if (!d) return "";
  var names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
  // getUTCDay: 0=Sun … convert to Mon-first
  return names[(d.getUTCDay() + 6) % 7];
}

/** Error fields for a backend that failed on both binary candidates. */
function backendFailure(lastError, arch) {
  var isExecError = /exec format error|cannot execute binary file|No such file/i.test(lastError);
  return {
    state: "error",
    errorCode: isExecError ? "exec_error" : "backend_error",
    error: isExecError
      ? "Backend cannot run on this architecture (" + arch + ")"
      : "Backend failed to start"
  };
}

var MIN_HEALTHY_RUN_MS = 10000;

/**
 * Classify a stopped watch process. `s` carries `started`, `deliberate`,
 * `ranMs`, `binary` ("bundled" | "fallback" | ""), and the current
 * `bundledFailed` / `fallbackFailed` latches.
 *
 * Returns `{ kind, delay, bundledFailed, fallbackFailed }` where `kind` is
 * "deliberate" (leave state alone), "exited" (report, retry), "retry" (latch
 * and try the other binary) or "exhausted" (both binaries failed).
 */
function watchExit(s) {
  var out = {
    kind: "deliberate",
    delay: 0,
    bundledFailed: s.bundledFailed,
    fallbackFailed: s.fallbackFailed
  };
  if (s.deliberate && s.started) return out;
  if (s.started && !(s.ranMs < MIN_HEALTHY_RUN_MS)) {
    // A long run is not a broken binary, but an unexpected exit must not look
    // healthy for the whole retry delay.
    out.kind = "exited";
    out.delay = 5000;
    return out;
  }
  if (s.binary === "bundled") out.bundledFailed = true;
  else if (s.binary === "fallback") out.fallbackFailed = true;
  if (out.bundledFailed && out.fallbackFailed) {
    out.kind = "exhausted";
  } else {
    out.kind = "retry";
    out.delay = 2000;
  }
  return out;
}

/**
 * Build argv + stdin for one backend launch. Private fields (vault root,
 * archive pattern, todo text) travel only in the returned JSON payload, never
 * in argv; `--stdin` is appended here so every launch uses the same channel.
 */
function launchSpec(args, fields, settings) {
  var payload = {};
  if (fields) {
    var keys = Object.keys(fields);
    for (var i = 0; i < keys.length; i++) payload[keys[i]] = fields[keys[i]];
  }
  if (settings && settings.vault) payload.vault = settings.vault;
  if (settings && settings.archiveFolder) payload.archiveFolder = settings.archiveFolder;
  return {
    args: (args || []).concat(["--stdin"]),
    stdin: JSON.stringify(payload)
  };
}

/**
 * Classify a stopped action process. `s` carries `started`, `pending`,
 * `retried`, `binary`, `bundledFailed` and `fallbackFailed`.
 *
 * Returns `{ kind, bundledFailed, fallbackFailed }` where `kind` is "done"
 * (clear the pending action), "exhausted" (both binaries failed), "abandon"
 * (retry already spent) or "retry" (latch and relaunch with the other binary).
 */
function actionExit(s) {
  var out = {
    kind: "done",
    bundledFailed: s.bundledFailed,
    fallbackFailed: s.fallbackFailed
  };
  if (s.started || !s.pending) return out;
  if (s.binary === "bundled") out.bundledFailed = true;
  else if (s.binary === "fallback") out.fallbackFailed = true;
  if (out.bundledFailed && out.fallbackFailed) {
    out.kind = "exhausted";
  } else if (s.retried) {
    out.kind = "abandon";
  } else {
    out.kind = "retry";
  }
  return out;
}

/** Interaction state for the panel, kept free of QML bindings. */
function panelState(fields) {
  return Object.assign({
    selectedIndex: -1,
    editingLine: -1,
    editingOriginal: "",
    pendingAppendCount: 0,
    todoMenuOpen: false,
    todoMenuTodo: null
  }, fields);
}

/** Apply one panel interaction event and return the next state. */
function panelReduce(state, event) {
  var s = state || panelState();
  var next = Object.assign({}, s);
  var count = Number(event && event.count);
  if (!isFinite(count) || count < 0) count = 0;
  switch (event && event.type) {
    case "select":
      next.selectedIndex = Number(event.index);
      break;
    case "move":
      if (count === 0) next.selectedIndex = -1;
      else if (s.selectedIndex < 0) next.selectedIndex = event.dy > 0 ? 0 : count - 1;
      else next.selectedIndex = Math.max(0, Math.min(count - 1, s.selectedIndex + event.dy));
      break;
    case "shownChanged": {
      var todos = Array.isArray(event.todos) ? event.todos : [];
      var n = todos.length;
      if (n === 0) next.selectedIndex = -1;
      else if (s.selectedIndex >= n) next.selectedIndex = n - 1;
      if (s.editingLine >= 0) {
        var stillThere = false;
        for (var i = 0; i < n; i++) {
          if (todos[i].line === s.editingLine) { stillThere = true; break; }
        }
        if (!stillThere) {
          next.editingLine = -1;
          next.editingOriginal = "";
        }
      }
      break;
    }
    case "todosChanged":
      if (s.pendingAppendCount > 0 && count > 0) {
        next.pendingAppendCount = s.pendingAppendCount - 1;
        next.selectedIndex = event.sortOrder === "newest" ? 0 : count - 1;
      }
      break;
    case "appendStarted":
      next.pendingAppendCount = s.pendingAppendCount + 1;
      break;
    case "viewFailed":
      next.pendingAppendCount = 0;
      break;
    case "dateChanged":
    case "open":
      next.selectedIndex = -1;
      next.editingLine = -1;
      next.editingOriginal = "";
      next.todoMenuOpen = false;
      next.todoMenuTodo = null;
      break;
    case "close":
      next.editingLine = -1;
      next.editingOriginal = "";
      next.todoMenuOpen = false;
      next.todoMenuTodo = null;
      break;
    case "startEdit":
      if (event.todo) {
        next.editingLine = event.todo.line;
        next.editingOriginal = event.todo.text;
      }
      break;
    case "cancelEdit":
      next.editingLine = -1;
      next.editingOriginal = "";
      break;
    case "openMenu":
      if (event.todo) {
        next.todoMenuTodo = event.todo;
        next.todoMenuOpen = true;
      }
      break;
    case "closeMenu":
      next.todoMenuOpen = false;
      next.todoMenuTodo = null;
      break;
  }
  return next;
}

/** Edit command to dispatch for the current edit state, or null. */
function panelEditCommand(state, newText) {
  var trimmed = String(newText || "").trim();
  if (!state || trimmed === "" || trimmed === state.editingOriginal) return null;
  return { line: state.editingLine, expectText: state.editingOriginal, text: trimmed };
}
