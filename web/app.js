"use strict";
const $ = s => document.querySelector(s);
const root = document.documentElement, main = $("#main"), doc = $("#doc");
const PATH = document.body.dataset.path;
const store = {
  get(k) { try { return localStorage.getItem("mdv." + k); } catch { return null; } },
  set(k, v) { try { localStorage.setItem("mdv." + k, v); } catch {} },
};

// Paths here are /C:/a/b.md on Windows; this is how people write them.
const nativePath = p => /^\/[a-z]:/i.test(p) ? p.slice(1).replaceAll("/", "\\") : p;
const viewUrl = path => "/view" + path.split("/").map(encodeURIComponent).join("/");

// ---------- Math ----------
// From the `katex_macros` setting in Neovim.
const MACROS = (() => { try { return JSON.parse(root.dataset.macros || "{}"); } catch { return {}; } })();
function drawMath(scope) {
  for (const el of scope.querySelectorAll("[data-math-style], code.language-math")) {
    if (el.dataset.tex !== undefined) continue;
    const tex = el.textContent;
    el.dataset.tex = tex;
    const displayMode = el.dataset.mathStyle !== "inline";
    try { katex.render(tex, el, { displayMode, throwOnError: false, strict: "ignore", macros: { ...MACROS } }); }
    catch { el.textContent = tex; }
  }
}

// Draws what is on screen at once and the rest in short slices, so a document with
// thousands of formulas is readable and scrollable right away.
function drawMathAround(place) {
  const todo = new Set(blocks().filter(b => b.querySelector("[data-math-style], code.language-math")));
  const draw = b => { drawMath(b); todo.delete(b); };
  place();
  for (const b of [...todo]) {
    const r = b.getBoundingClientRect();
    if (r.bottom > -innerHeight / 2 && r.top < innerHeight * 1.5) draw(b);
  }
  place();
  const slice = () => {
    const pos = position(), end = performance.now() + 12;
    for (const b of todo) {
      if (b.isConnected) draw(b); else todo.delete(b);
      if (performance.now() > end) break;
    }
    moveTo(pos);
    if (todo.size) setTimeout(slice);
  };
  if (todo.size) setTimeout(slice);
}
// Plain text with $…$ parts drawn as math, for bookmark labels.
function rich(el, text) {
  text.split(/\$([^$]+)\$/).forEach((part, i) => {
    if (i % 2 === 0) return el.append(part);
    const span = document.createElement("span");
    try { katex.render(part, span, { throwOnError: false, strict: "ignore", macros: { ...MACROS } }); }
    catch { span.textContent = part; }
    el.append(span);
  });
}

// ---------- Blocks ----------
const blocks = () => [...doc.querySelectorAll(":scope > .b")];
const lineOf = el => {
  const b = el.closest(".b");
  if (!b) return 1;
  const l = el === b ? 0 : +(el.closest("[data-l]")?.dataset.l ?? 0);
  return +b.dataset.line + l;
};

function applyPatch({ order, html, title }) {
  const have = new Map(blocks().map(b => [b.dataset.id, b]));
  const keep = new Set(order.map(o => o[0]));
  for (const [id, el] of have) if (!keep.has(id)) el.remove();
  let next = doc.querySelector(":scope > .b");
  for (const [id, line] of order) {
    let el = have.get(id);
    if (!el) {
      el = document.createElement("div");
      el.className = "b";
      el.dataset.id = id;
      el.innerHTML = html[id] ?? "";
      drawMath(el);
    }
    el.dataset.line = line;
    if (el === next) next = next.nextElementSibling;
    else doc.insertBefore(el, next);
  }
  if (title) document.title = title;
  placeMarks(true);
}

// ---------- Scroll memory ----------
// Each history entry remembers the block at the top of the screen, so going back lands on
// the same text even if the file changed or the window was resized in between.
history.scrollRestoration = "manual";
const BAR = () => $("#bar").offsetHeight;
function position() {
  const top = main.getBoundingClientRect().top + BAR();
  const all = blocks();
  let lo = 0, hi = all.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (all[mid].getBoundingClientRect().bottom > top) hi = mid; else lo = mid + 1;
  }
  const b = all[lo];
  return { y: main.scrollTop, id: b?.dataset.id, dy: b ? b.getBoundingClientRect().top - top : 0 };
}
let saveTimer = 0;
function savePosition() {
  clearTimeout(saveTimer); saveTimer = 0;
  history.replaceState({ ...history.state, pos: position() }, "");
}
main.addEventListener("scroll", () => { saveTimer ||= setTimeout(savePosition, 150); }, { passive: true });
addEventListener("pagehide", savePosition);

let settle = null;  // keeps the target in place while images above it load
function holdAt(place) {
  settle?.abort();
  settle = new AbortController();
  const { signal } = settle;
  place();
  const stop = () => settle?.abort();
  for (const ev of ["wheel", "touchstart", "keydown", "mousedown"]) addEventListener(ev, stop, { signal, passive: true });
  for (const img of doc.querySelectorAll("img"))
    if (!img.complete) img.addEventListener("load", place, { signal });
  document.fonts?.ready.then(() => { if (!signal.aborted) place(); });
}
function moveTo(pos) {
  const b = pos.id && doc.querySelector(`:scope > .b[data-id="${CSS.escape(pos.id)}"]`);
  if (!b) { main.scrollTop = pos.y; return; }
  const off = b.getBoundingClientRect().top - main.getBoundingClientRect().top - BAR() - pos.dy;
  if (Math.abs(off) >= 1) main.scrollTop += off;
}
const restore = pos => holdAt(() => moveTo(pos));
function toHash() {
  let id = location.hash.slice(1);
  if (!id) return false;
  try { id = decodeURIComponent(id); } catch {}
  const el = document.getElementById(id) ?? document.getElementById(id.toLowerCase());
  if (!el || !doc.contains(el)) return false;
  holdAt(() => (el.closest("h1,h2,h3,h4,h5,h6,li") ?? el).scrollIntoView());
  return true;
}
function show(el) {
  holdAt(() => el.scrollIntoView({ block: "center" }));
  el.classList.remove("flash"); void el.offsetWidth; el.classList.add("flash");
}
addEventListener("popstate", e => {
  if (e.state?.pos) restore(e.state.pos);
  else if (!toHash()) main.scrollTop = 0;
});

document.addEventListener("click", e => {
  const back = e.target.closest?.("[data-back]");
  if (back) return history.back();
  const a = e.target.closest?.("a[href]");
  if (!a || e.button || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  if (a.origin !== location.origin) { a.target = "_blank"; a.rel = "noopener"; return; }
  savePosition();
  if (a.hash && a.pathname === location.pathname) {
    e.preventDefault();
    history.pushState(null, "", a.hash);
    toHash();
  }
});

// ---------- Bookmarks ----------
// { id, path, line, heading, text, label, created }. `text` is the block's source-like text;
// it finds the block again after edits, with the line number only breaking ties.
const TEXT_MAX = 160;
const loadMarks = () => { try { return JSON.parse(store.get("bookmarks")) ?? []; } catch { return []; } };
let marks = loadMarks();
const saveMarks = () => store.set("bookmarks", JSON.stringify(marks));

function textOf(el) {
  let s = "";
  (function walk(n) {
    for (const c of n.childNodes) {
      if (c.nodeType === 3) s += c.data;
      else if (c.nodeType === 1) {
        if (c.matches("[data-math-style], code.language-math")) s += `$${c.dataset.tex ?? c.textContent}$`;
        else if (c.matches(".pin") || (el.tagName === "LI" && c.matches("ul, ol"))) continue;
        else if (c.tagName === "IMG") s += c.alt || c.getAttribute("src");
        else walk(c);
      }
    }
  })(el);
  return s.replace(/\s+/g, " ").trim().slice(0, TEXT_MAX);
}
const targets = () => [...doc.querySelectorAll(":scope > .b, li")];
const targetAt = node => {
  const el = node?.closest?.("#doc li, #doc > .b");
  return el && doc.contains(el) && !el.querySelector(".missing") ? el : null;
};
function headingFor(el) {
  let b = el.closest(".b");
  for (; b; b = b.previousElementSibling) {
    const a = b.querySelector(":scope > :is(h1,h2,h3,h4,h5,h6)");
    if (a) return textOf(a);
  }
  return "";
}
function similarity(a, b) {
  const A = new Set(a.toLowerCase().split(" ")), B = new Set(b.toLowerCase().split(" "));
  let same = 0;
  for (const w of A) if (B.has(w)) same++;
  return (2 * same) / (A.size + B.size);
}
// Returns the element for a bookmark: same text first, else a similar block nearby.
function locate(m, all) {
  let best = null, bestD = Infinity;
  for (const t of all) {
    const d = Math.abs(t.line - m.line);
    if (t.text === m.text && d < bestD) { best = t; bestD = d; }
  }
  if (best) return best;
  let score = 0.5;
  for (const t of all) {
    if (Math.abs(t.line - m.line) > 15) continue;
    const s = similarity(t.text, m.text);
    if (s >= score) { best = t; score = s + 1e-6; }
  }
  return best;
}

const placed = new Map();  // element -> bookmark
const lost = new Set();
function placeMarks(edited = false) {
  for (const p of doc.querySelectorAll(".pin.on")) p.remove();
  placed.clear(); lost.clear();
  const mine = marks.filter(m => m.path === PATH);
  if (mine.length) {
    const all = targets().map(el => ({ el, line: lineOf(el), text: textOf(el) }));
    let changed = false;
    for (const m of mine) {
      const t = locate(m, all);
      if (!t) { lost.add(m.id); continue; }
      placed.set(t.el, m);
      pin(t.el, true);
      const heading = headingFor(t.el);
      if (m.text !== t.text || m.line !== t.line || m.heading !== heading) {
        Object.assign(m, { text: t.text, line: t.line, heading });
        changed = true;
      }
    }
    if (changed) saveMarks();
  }
  if (hover && (edited || placed.has(hover))) setHover(null);
  drawPanel();
}

function pin(el, on) {
  const b = document.createElement("button");
  b.className = "pin" + (on ? " on" : "");
  b.textContent = on ? "★" : "☆";
  b.title = on ? "Remove bookmark (b)" : "Bookmark (b)";
  b.setAttribute("aria-label", b.title);
  b.addEventListener("click", e => { e.preventDefault(); toggleMark(el); });
  el.prepend(b);
  // Line up with the text of the block (its first child may have a margin or padding),
  // and put list item stars in the same gutter as all others.
  const box = el.getBoundingClientRect();
  if (el.tagName === "LI") b.style.left = `${doc.getBoundingClientRect().left - box.left - 32}px`;
  const first = el.tagName === "LI" ? null : b.nextElementSibling;
  if (first) {
    const cs = getComputedStyle(first), size = parseFloat(cs.fontSize);
    const line = parseFloat(cs.lineHeight) || size * 1.7;
    b.style.top = `${first.getBoundingClientRect().top - box.top + parseFloat(cs.paddingTop) + (line - 25.5) / 2}px`;
  }
  return b;
}

let hover = null, hoverPin = null;
function setHover(el) {
  if (el === hover) return;
  hoverPin?.remove(); hoverPin = null;
  hover = el;
  if (el && !placed.has(el)) hoverPin = pin(el, false);
}
main.addEventListener("mousemove", e => {
  let el = targetAt(e.target);
  if (!el) {
    // In the gutter: use the block on the same height, so the star can be reached.
    const r = doc.getBoundingClientRect();
    if (e.clientX >= r.left - 40 && e.clientX < r.left + 8)
      el = targetAt(document.elementFromPoint(r.left + Math.min(60, r.width / 2), e.clientY));
    if (!el && e.target.closest("#column")) return;
  }
  setHover(el);
}, { passive: true });
main.addEventListener("mouseleave", () => setHover(null));

function toggleMark(el) {
  const old = placed.get(el);
  marks = loadMarks();
  if (old) marks = marks.filter(m => m.id !== old.id);
  else marks.push({
    id: Date.now().toString(36) + Math.random().toString(36).slice(2, 6),
    path: PATH, line: lineOf(el), heading: headingFor(el), text: textOf(el), label: "", created: Date.now(),
  });
  saveMarks();
  setHover(null);
  placeMarks();
}
function topTarget() {
  const r = doc.getBoundingClientRect(), top = main.getBoundingClientRect().top + BAR();
  return targets().find(t => t.getBoundingClientRect().top >= top - 4 && t.getBoundingClientRect().top < innerHeight)
    ?? targetAt(document.elementFromPoint(r.left + 60, top + 20));
}

function jump(m) {
  if (m.path !== PATH) {
    savePosition();
    location.assign(viewUrl(m.path) + "#mdv-mark=" + m.id);
    return;
  }
  const el = [...placed].find(([, x]) => x.id === m.id)?.[0];
  savePosition();
  history.pushState(null, "");
  if (el) show(el); else showLine(m.line);
  savePosition();
}
function showLine(line) {
  let best = null;
  for (const t of doc.querySelectorAll(":scope > .b, [data-l]")) if (lineOf(t) <= line) best = t; else break;
  if (best) show(best);
}

let editing = null;
function drawPanel() {
  $("#count").textContent = marks.filter(m => m.path === PATH).length;
  const list = $("#marks");
  if (editing && list.querySelector("input")) return;  // do not disturb typing
  list.replaceChildren();
  if (!marks.length) {
    const p = document.createElement("p");
    p.className = "empty";
    p.innerHTML = "No bookmarks yet. Point at a block and click its ☆, or press <kbd>b</kbd>.";
    return list.append(p);
  }
  const files = new Map();
  for (const m of marks) files.set(m.path, [...(files.get(m.path) ?? []), m]);
  const order = [...files.keys()].sort((a, b) => (b === PATH) - (a === PATH) || a.localeCompare(b));
  for (const path of order) {
    const h = document.createElement("div");
    h.className = "file"; h.title = nativePath(path); h.textContent = path.split("/").pop();
    list.append(h);
    for (const m of files.get(path).sort((a, b) => a.line - b.line)) list.append(markRow(m));
  }
}
function markRow(m) {
  const row = document.createElement("div");
  row.className = "mark" + (lost.has(m.id) ? " lost" : "");
  if (editing === m.id) {
    const input = document.createElement("input");
    input.value = m.label; input.placeholder = m.text || "Label"; input.setAttribute("aria-label", "Bookmark label");
    let done = false;
    const finish = keep => {
      if (done) return;
      done = true; editing = null;
      if (keep) {
        marks = loadMarks();
        const x = marks.find(y => y.id === m.id);
        if (x) x.label = input.value.trim();
        saveMarks();
      }
      input.remove();
      placeMarks();
    };
    input.addEventListener("keydown", e => {
      e.stopPropagation();
      if (e.key === "Enter") finish(true);
      if (e.key === "Escape") finish(false);
    });
    input.addEventListener("blur", () => finish(true));
    row.append(input);
    queueMicrotask(() => input.focus());
    return row;
  }
  const go = document.createElement("button");
  go.className = "go";
  go.title = lost.has(m.id) ? "The bookmarked text is gone; goes to its last known line" : m.text;
  const label = document.createElement("span"), sub = document.createElement("span");
  label.className = "label"; sub.className = "sub";
  rich(label, m.label || m.text || `Line ${m.line}`);
  rich(sub, [m.heading !== m.text && m.heading, `line ${m.line}`].filter(Boolean).join(" · "));
  go.append(label, sub);
  go.onclick = () => jump(m);
  const act = (text, title, cls, fn) => {
    const b = document.createElement("button");
    b.className = "act " + cls; b.textContent = text; b.title = title; b.setAttribute("aria-label", title);
    b.onclick = fn;
    return b;
  };
  row.append(go,
    act("✎", "Rename", "", () => { editing = m.id; drawPanel(); }),
    act("✕", "Remove", "del", () => { marks = loadMarks().filter(x => x.id !== m.id); saveMarks(); placeMarks(); }));
  return row;
}
function togglePanel(open = !root.classList.contains("panel-open")) {
  const pos = position();
  root.classList.toggle("panel-open", open);
  store.set("panel", open ? "1" : "0");
  fitPath();
  if (!files.hidden) placeFiles();
  restore(pos);
}
$("#panel-toggle").onclick = () => togglePanel();
$("#panel-close").onclick = () => togglePanel(false);

// ---------- File browser ----------
const files = $("#files"), PARENT = PATH.slice(0, PATH.lastIndexOf("/")) || "/";
const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" }).compare;
const ICON = {
  folder: "M1.500 4a1 1 0 0 1 1-1h3.200l1.500 1.700h6.300a1 1 0 0 1 1 1v6.800a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z",
  file: "M4 1.500h5.500L13 5v9.500H4zM9.500 1.500V5H13",
  up: "M8 13V3.500M4 7.500l4-4 4 4",
};
let filesDir = null, filesAsked = 0;

// Uses the free space left of the text; returns false when it has to cover some of it.
function placeFiles() {
  const left = main.getBoundingClientRect().left + 14;
  const free = doc.getBoundingClientRect().left - 36 - left;
  files.style.left = left + "px";
  files.style.width = Math.min(Math.max(free, 220), 340, innerWidth - left - 14) + "px";
  return free >= 220;
}
function closeFiles() {
  filesAsked++;
  if (files.contains(document.activeElement)) document.activeElement.blur();
  files.hidden = true; filesDir = null;
  for (const c of document.querySelectorAll(".crumb.on")) c.classList.remove("on");
}
function fileItem(tag, icon, name, cls = "") {
  const el = document.createElement(tag), text = document.createElement("span");
  el.className = "item " + cls;
  el.innerHTML = `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.400" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true"><path d="${ICON[icon]}"/></svg>`;
  text.textContent = name;
  el.append(text);
  return el;
}
// `from` is the folder we came up out of; it gets the focus. `keep` leaves the list where
// it is scrolled to, for refreshing one that is already showing.
async function browse(dir, { focus = false, from = null, keep = false } = {}) {
  const asked = ++filesAsked;
  let data = null, problem = "";
  try {
    const r = await fetch("/_/ls?path=" + encodeURIComponent(dir));
    if (r.ok) data = await r.json(); else problem = await r.text();
  } catch { problem = "The preview server is not running."; }
  if (asked !== filesAsked) return;  // closed, or another folder was chosen meanwhile
  filesDir = dir;
  const list = files.querySelector(".list"), join = name => (dir === "/" ? "" : dir) + "/" + name;
  files.querySelector("b").textContent = dir.split("/").pop() || "/";
  files.querySelector("b").title = nativePath(dir);
  const items = [];
  const folder = (icon, name, path, opts) => {
    const b = fileItem("button", icon, name, "folder");
    b.onclick = () => browse(path, { focus: true, ...opts });
    items.push(b);
    return b;
  };
  const parent = dir === "/" ? null : dir.slice(0, dir.lastIndexOf("/")) || "/";
  if (parent) folder("up", "..", parent, { from: dir.split("/").pop() }).dataset.up = "";
  let target = null, here = null;
  for (const name of data?.dirs.sort(byName) ?? []) {
    const b = folder("folder", name, join(name));
    if (name === from) target = b;
  }
  // .md goes without saying; rarer extensions (.mdx, .markdown) stay visible.
  const short = name => name.replace(/\.md$/i, "");
  for (const name of data?.files.sort((a, b) => byName(short(a), short(b))) ?? []) {
    const a = fileItem("a", "file", short(name));
    a.title = name;
    a.href = viewUrl(join(name));
    if (join(name).normalize() === PATH.normalize()) { a.classList.add("here"); a.setAttribute("aria-current", "page"); here = a; }
    items.push(a);
  }
  const scroll = list.scrollTop;
  list.replaceChildren(...items);
  if (keep) list.scrollTop = scroll;
  if (!data?.files.length && !data?.dirs.length) {
    const p = document.createElement("p");
    p.className = "note"; p.textContent = problem || "No markdown files here.";
    list.append(p);
  }
  for (const c of document.querySelectorAll(".crumb")) c.classList.toggle("on", c.dataset.dir === dir);
  files.hidden = false;
  placeFiles();
  if (!keep) {
    list.scrollTop = 0;
    (target ?? here)?.scrollIntoView({ block: "nearest" });
  }
  if (focus) (target ?? here ?? items[0])?.focus({ preventScroll: true, focusVisible: false });
}
document.addEventListener("click", e => {
  const crumb = e.target.closest?.(".crumb");
  if (crumb) return crumb.dataset.dir === filesDir ? closeFiles() : browse(crumb.dataset.dir, { focus: true });
  // composedPath: the clicked item may already have been replaced by the next listing.
  if (!files.hidden && !e.composedPath().includes(files)) closeFiles();
});
files.addEventListener("click", e => {
  // Stay open on the page we go to, unless it would cover that page's text.
  if (e.target.closest("a") && !e.metaKey && !e.ctrlKey && !e.shiftKey && placeFiles())
    try {
      const list = files.querySelector(".list");
      sessionStorage.setItem("mdv.files", JSON.stringify({
        dir: filesDir, title: files.querySelector("b").textContent, html: list.innerHTML,
        scroll: list.scrollTop, left: files.style.left, width: files.style.width,
      }));
    } catch {}
});
files.addEventListener("keydown", e => {
  const items = [...files.querySelectorAll(".item")], i = items.indexOf(document.activeElement);
  if (e.key === "ArrowDown") items[Math.min(i + 1, items.length - 1)]?.focus();
  else if (e.key === "ArrowUp") items[Math.max(i - 1, 0)]?.focus();
  else if (e.key === "ArrowLeft" || e.key === "Backspace") files.querySelector("[data-up]")?.click();
  else if (e.key === "ArrowRight" && items[i]?.matches(".folder:not([data-up])")) items[i].click();
  else return;
  e.preventDefault();
});
$("#files-close").onclick = closeFiles;
// A long path shows its end, where the nearest folders are.
function fitPath() {
  const d = $("#bar .dir");
  d.classList.toggle("cut", d.scrollWidth > d.clientWidth + 1);
  d.scrollLeft = d.scrollWidth;
}
addEventListener("resize", () => { fitPath(); if (!files.hidden) placeFiles(); });

// ---------- Print ----------
// Formulas and tables wider than the column scroll on screen; on paper they shrink to fit.
addEventListener("beforeprint", () => {
  drawMath(doc);  // a long document may still have some waiting
  // Paper always uses the normal column, so measure with that.
  const full = root.classList.contains("full"), pos = position();
  root.classList.remove("full");
  const cs = getComputedStyle($("#column"));
  const width = parseFloat(cs.maxWidth) - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
  for (const el of doc.querySelectorAll(".katex-display, table")) {
    // The formula's box always spans the line; its parts give the real width.
    const inner = el.matches("table") ? el.scrollWidth
      : [...el.querySelectorAll(".katex-html > :is(.base, .tag)")].reduce((w, b) => w + b.getBoundingClientRect().width, 0);
    const room = el.parentElement.closest("li, blockquote, .markdown-alert")?.clientWidth ?? width;
    const fit = Math.min(width, room) / Math.max(inner, 1);
    if (fit < 1) el.style.setProperty("--fit", (fit * 0.99).toFixed(3));
    else el.style.removeProperty("--fit");
  }
  if (full) { root.classList.add("full"); moveTo(pos); }
});

// ---------- Copy path ----------
let copied = 0;
$("#copy").onclick = async () => {
  const b = $("#copy");
  let ok = true;
  try { await navigator.clipboard.writeText(nativePath(PATH)); } catch { ok = false; }
  b.classList.toggle("ok", ok);
  b.title = ok ? "Copied" : "The browser did not allow copying";
  clearTimeout(copied);
  copied = setTimeout(() => { b.classList.remove("ok"); b.title = "Copy full path"; }, 1500);
};

// ---------- Settings ----------
function drawSettings() {
  $("#theme").setAttribute("aria-checked", root.dataset.theme === "dark");
  $("#full").setAttribute("aria-checked", root.classList.contains("full"));
}
function toggleTheme() {
  root.dataset.theme = root.dataset.theme === "dark" ? "light" : "dark";
  store.set("theme", root.dataset.theme);
  drawSettings();
}
// Remembered per file: a list of the paths shown in full width. boot.js reads it too.
const loadFull = () => { try { return JSON.parse(store.get("full")) ?? []; } catch { return []; } };
function setFull(on) {
  if (on === root.classList.contains("full")) return;
  const pos = position();
  root.classList.toggle("full", on);
  fitPath();
  if (!files.hidden) placeFiles();
  restore(pos);
  drawSettings();
}
function toggleFull() {
  const on = !root.classList.contains("full"), path = PATH.normalize();
  const others = loadFull().filter(p => p !== path);
  store.set("full", JSON.stringify(on ? [...others, path] : others));
  setFull(on);
}
$("#theme").onclick = toggleTheme;
$("#full").onclick = toggleFull;

const menu = $("#menu"), menuButton = $("#settings");
function openMenu(open, focus = false) {
  if (!open && menu.contains(document.activeElement)) menuButton.focus({ focusVisible: focus });
  menu.hidden = !open;
  menuButton.setAttribute("aria-expanded", open);
  if (open && focus) menu.querySelector("button").focus();
}
// detail is 0 when the button was pressed with the keyboard.
menuButton.onclick = e => openMenu(menu.hidden, e.detail === 0);
document.addEventListener("click", e => {
  if (!menu.hidden && !menu.contains(e.target) && !menuButton.contains(e.target)) openMenu(false);
});
menu.addEventListener("keydown", e => {
  const items = [...menu.querySelectorAll("button")], i = items.indexOf(document.activeElement);
  const to = { ArrowDown: i + 1, ArrowUp: i - 1 + items.length, Home: 0, End: items.length - 1 }[e.key];
  if (to !== undefined) { e.preventDefault(); items[to % items.length].focus(); }
  else if (e.key === "Tab") openMenu(false);
});

addEventListener("storage", e => {
  if (e.key === "mdv.bookmarks") { marks = loadMarks(); placeMarks(); }
  if (e.key === "mdv.theme" && e.newValue) { root.dataset.theme = e.newValue; drawSettings(); }
  if (e.key === "mdv.full") setFull(loadFull().includes(PATH.normalize()));
});
addEventListener("keydown", e => {
  if (e.metaKey || e.ctrlKey || e.altKey || e.target.closest?.("input, textarea, select")) return;
  if (e.key === "b") { const el = hover ?? topTarget(); if (el) toggleMark(el); }
  else if (e.key === "B") togglePanel();
  else if (e.key === "t") toggleTheme();
  else if (e.key === "w") toggleFull();
  else if (e.key === "f") { if (files.hidden) browse(PARENT, { focus: true }); else closeFiles(); }
  else if (e.key === "Escape") { if (menu.hidden) closeFiles(); else openMenu(false, true); }
});

// ---------- Live connection ----------
let ws = null, retry = 0, timer = 0;
function connect() {
  clearTimeout(timer);
  if (ws) return;
  const s = ws = new WebSocket(`ws://${location.host}/_/ws?path=${encodeURIComponent(PATH)}`);
  s.onopen = () => {
    retry = 0;
    s.send(JSON.stringify({ t: "hello", blocks: blocks().map(b => [b.dataset.id, +b.dataset.line]) }));
    if (document.visibilityState === "visible") s.send('{"t":"active"}');
    live(true);
  };
  s.onmessage = e => {
    const m = JSON.parse(e.data);
    if (m.t === "patch") { doc.querySelector(".missing")?.remove(); applyPatch(m); }
    else if (m.t === "scroll") showLine(m.line);
    else if (m.t === "navigate") { savePosition(); location.assign(m.url); }
  };
  s.onclose = () => {
    if (ws !== s) return;
    ws = null; live(false);
    timer = setTimeout(connect, Math.min(5000, 250 * 2 ** retry++));
  };
}
function live(on) {
  $("#live").classList.toggle("on", on);
  $("#live").title = on ? "Live: edits in Neovim appear here" : "Not connected: preview server is not running";
}
const active = () => {
  if (document.visibilityState !== "visible") return;
  if (ws?.readyState === 1) ws.send('{"t":"active"}'); else { retry = 0; connect(); }
};
document.addEventListener("visibilitychange", active);
addEventListener("focus", active);
// Closing the socket lets the browser keep the page in memory, which makes Back instant.
addEventListener("pagehide", () => { const s = ws; ws = null; clearTimeout(timer); s?.close(); });
addEventListener("pageshow", e => { if (e.persisted) { marks = loadMarks(); placeMarks(); connect(); } });

// ---------- Start ----------
drawSettings();
fitPath();
try {
  const saved = JSON.parse(sessionStorage.getItem("mdv.files"));
  sessionStorage.removeItem("mdv.files");
  if (saved) { filesDir = saved.dir; browse(saved.dir, { keep: true }); }
} catch {}
placeMarks();
const wanted = /^#mdv-mark=(\w+)$/.exec(location.hash)?.[1];
drawMathAround(() => {
  if (wanted) {
    const el = [...placed].find(([, m]) => m.id === wanted)?.[0];
    const m = marks.find(x => x.id === wanted);
    if (el) show(el); else if (m) showLine(m.line);
  } else if (history.state?.pos) restore(history.state.pos);
  else toHash();
});
if (wanted) history.replaceState(history.state, "", location.pathname);
connect();
