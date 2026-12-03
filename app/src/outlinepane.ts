import { registerCommand } from "./commands";
import { activeEntry, parseOutline, type Outline } from "./outline";
import { ICONS, svgIcon } from "./overlay";
import { onWorkspaceChange, type Workspace } from "./workspace";
import "./outline.css";

const SPLIT_KEY = "uberleaf:outline-split";
const COLLAPSED_KEY = "uberleaf:collapsed-panes";

const column = document.getElementById("files")!;
const filesPane = document.getElementById("files-pane")!;
const outlinePane = document.getElementById("outline-pane")!;
const splitter = document.getElementById("pane-splitter")!;
const list = document.getElementById("outline-list")!;

let outline: Outline = { entries: [], labels: [], starts: new Map() };
let rows: HTMLElement[] = [];
let activeIndex = -1;
let signature = "";

function collapsedPanes(): Set<string> {
  return new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "[]"));
}

function layout() {
  const collapsed = collapsedPanes();
  for (const pane of [filesPane, outlinePane]) {
    const closed = collapsed.has(pane.id);
    pane.classList.toggle("collapsed", closed);
    pane.querySelector(".pane-head")!.setAttribute("aria-expanded", String(!closed));
  }
  const bothOpen = !collapsed.has(filesPane.id) && !collapsed.has(outlinePane.id);
  splitter.hidden = !bothOpen;
  const split = Number(localStorage.getItem(SPLIT_KEY) ?? "0.55");
  filesPane.style.flexGrow = bothOpen ? String(split) : "1";
  outlinePane.style.flexGrow = bothOpen ? String(1 - split) : "1";
}

function togglePane(pane: HTMLElement, open?: boolean) {
  const collapsed = collapsedPanes();
  const close = open === undefined ? !collapsed.has(pane.id) : !open;
  if (close) collapsed.add(pane.id);
  else collapsed.delete(pane.id);
  localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...collapsed]));
  layout();
}

function initSplitter() {
  splitter.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    splitter.setPointerCapture(event.pointerId);
    splitter.classList.add("dragging");
    const top = filesPane.getBoundingClientRect().top;
    const height = outlinePane.getBoundingClientRect().bottom - top;
    const move = (moved: PointerEvent) => {
      const split = Math.min(0.85, Math.max(0.15, (moved.clientY - top) / height));
      localStorage.setItem(SPLIT_KEY, split.toFixed(3));
      layout();
    };
    const up = () => {
      splitter.classList.remove("dragging");
      splitter.removeEventListener("pointermove", move);
      splitter.removeEventListener("pointerup", up);
    };
    splitter.addEventListener("pointermove", move);
    splitter.addEventListener("pointerup", up);
  });
  splitter.addEventListener("dblclick", () => {
    localStorage.removeItem(SPLIT_KEY);
    layout();
  });
}

function render(workspace: Workspace) {
  const levels = outline.entries.filter((entry) => entry.level < 6).map((entry) => entry.level);
  const top = levels.length ? Math.min(...levels) : 0;
  rows = [];
  if (outline.entries.length === 0) {
    const empty = document.createElement("p");
    empty.className = "outline-empty";
    empty.textContent = "Sections, figures and tables appear here.";
    list.replaceChildren(empty);
    return;
  }
  const items = document.createElement("ul");
  items.className = "outline-list";
  outline.entries.forEach((entry, index) => {
    const item = document.createElement("li");
    const row = document.createElement("button");
    row.type = "button";
    const float = entry.level >= 6;
    row.className = float ? "outline-row outline-float" : `outline-row outline-level-${entry.level - top}`;
    const depth = float ? Math.max(0, (activeDepth(index) ?? 0) + 1) : entry.level - top;
    row.style.setProperty("--depth", String(depth));
    if (float) row.append(svgIcon(entry.kind === "figure" ? ICONS.figure : ICONS.table, "outline-icon"));
    const label = document.createElement("span");
    label.className = "outline-label";
    label.textContent = entry.title || "(untitled)";
    row.title = entry.path;
    row.append(label);
    row.addEventListener("click", () => workspace.reveal(entry.path, entry.from));
    item.append(row);
    items.append(item);
    rows.push(row);
  });
  list.replaceChildren(items);
  activeIndex = -1;
}

/** The depth of the nearest section heading before entry `index`, so floats nest under it. */
function activeDepth(index: number): number | null {
  const levels = outline.entries.filter((entry) => entry.level < 6).map((entry) => entry.level);
  const top = levels.length ? Math.min(...levels) : 0;
  for (let i = index - 1; i >= 0; i--) {
    if (outline.entries[i].level < 6) return outline.entries[i].level - top;
  }
  return null;
}

function markActive(workspace: Workspace) {
  const next = activeEntry(outline, workspace.current(), workspace.cursor());
  if (next === activeIndex) return;
  rows[activeIndex]?.removeAttribute("aria-current");
  activeIndex = next;
  const row = rows[activeIndex];
  if (!row) return;
  row.setAttribute("aria-current", "true");
  const box = list.getBoundingClientRect();
  const rowBox = row.getBoundingClientRect();
  if (rowBox.top < box.top || rowBox.bottom > box.bottom) row.scrollIntoView({ block: "nearest" });
}

function refresh(workspace: Workspace) {
  if (!workspace.isProject() || column.hidden) return;
  const files = workspace.files();
  const next = parseOutline(files, workspace.root());
  const nextSignature = JSON.stringify(next.entries.map((entry) => [entry.kind, entry.title, entry.path, entry.from]));
  outline = next;
  if (nextSignature !== signature) {
    signature = nextSignature;
    render(workspace);
  }
  markActive(workspace);
}

export function initOutline(workspace: Workspace) {
  for (const pane of [filesPane, outlinePane]) {
    pane.querySelector(".pane-head")!.addEventListener("click", () => togglePane(pane));
  }
  initSplitter();
  layout();
  onWorkspaceChange(() => refresh(workspace));
  registerCommand({
    id: "view.outline",
    title: "Show or Hide the Outline",
    when: () => workspace.isProject(),
    run: () => togglePane(outlinePane),
  });
  registerCommand({
    id: "view.files",
    title: "Show or Hide the File List",
    when: () => workspace.isProject(),
    run: () => togglePane(filesPane),
  });
}
