import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface Project {
  id: string;
  name: string;
  owner: string;
  lastUpdated: string;
  accessLevel: string;
  archived: boolean;
  trashed: boolean;
}

export interface ProjectFile {
  path: string;
  editable: boolean;
}

interface FileTree {
  projectId: string;
  files: ProjectFile[];
  root: string;
  current: string;
  edited: Set<string>;
  select: (path: string) => void;
}

interface Handlers {
  openProject: (project: Project) => Promise<boolean>;
  openScratch: () => void;
}

const body = document.getElementById("projects-body")!;
const account = document.getElementById("account")!;
const logout = document.getElementById("logout")!;
const scratch = document.getElementById("scratch")!;
const toggle = document.getElementById("sidebar-toggle")!;

let handlers: Handlers;
let projects: Project[] = [];
let currentId: string | null = null;
let tree: FileTree | null = null;

const ICONS = {
  chevron: '<path d="M6 4.5 9.5 8 6 11.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>',
  folder: '<path d="M2 4.5c0-.8.7-1.5 1.5-1.5h2.8l1.4 1.5h4.8c.8 0 1.5.7 1.5 1.5v5.5c0 .8-.7 1.5-1.5 1.5h-9c-.8 0-1.5-.7-1.5-1.5Z" fill="currentColor" opacity=".55"/>',
  tex: '<path d="M4 2.5h5l3 3v8H4Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M6 8h4M6 10.5h4" stroke="currentColor" stroke-width="1.1" stroke-linecap="round"/>',
  bib: '<path d="M4 3h7.5v10H5a1 1 0 0 1-1-1Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M4 11.5a1 1 0 0 1 1-1h6.5" fill="none" stroke="currentColor" stroke-width="1.1"/>',
  image: '<rect x="2.5" y="3.5" width="11" height="9" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="m4 11 2.8-3 2 2 1.4-1.4L12 11" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"/>',
  other: '<path d="M4 2.5h5l3 3v8H4Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>',
};

function icon(name: keyof typeof ICONS, className = "tree-icon"): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add(className);
  svg.innerHTML = ICONS[name];
  return svg;
}

function kind(path: string): keyof typeof ICONS {
  const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
  if (["tex", "ltx", "sty", "cls", "def", "cfg", "clo", "dtx", "tikz"].includes(ext)) return "tex";
  if (["bib", "bst", "bbx", "cbx"].includes(ext)) return "bib";
  if (["png", "jpg", "jpeg", "pdf", "eps", "svg", "gif"].includes(ext)) return "image";
  return "other";
}

interface Folder {
  folders: Map<string, Folder>;
  files: ProjectFile[];
}

function buildFolders(files: ProjectFile[]): Folder {
  const top: Folder = { folders: new Map(), files: [] };
  for (const file of files) {
    const parts = file.path.split("/");
    if (parts.some((part) => part.startsWith("."))) continue;
    let folder = top;
    for (const part of parts.slice(0, -1)) {
      if (!folder.folders.has(part)) folder.folders.set(part, { folders: new Map(), files: [] });
      folder = folder.folders.get(part)!;
    }
    folder.files.push(file);
  }
  return top;
}

function collapsedKey(projectId: string) {
  return `uberleaf:collapsed:${projectId}`;
}

function collapsedFolders(projectId: string): Set<string> {
  return new Set(JSON.parse(localStorage.getItem(collapsedKey(projectId)) ?? "[]"));
}

function renderFolder(folder: Folder, prefix: string, depth: number, open: FileTree, collapsed: Set<string>): HTMLUListElement {
  const list = document.createElement("ul");
  list.className = "tree-level";
  list.setAttribute("role", depth === 0 ? "tree" : "group");
  for (const name of [...folder.folders.keys()].sort((a, b) => a.localeCompare(b))) {
    const path = `${prefix}${name}`;
    const item = document.createElement("li");
    item.setAttribute("role", "treeitem");
    const expanded = !collapsed.has(path);
    item.setAttribute("aria-expanded", String(expanded));
    const row = document.createElement("button");
    row.className = "tree-row tree-folder-row";
    row.style.setProperty("--depth", String(depth));
    const label = document.createElement("span");
    label.className = "tree-label";
    label.textContent = name;
    row.append(icon("chevron", "tree-chevron"), icon("folder"), label);
    const children = renderFolder(folder.folders.get(name)!, `${path}/`, depth + 1, open, collapsed);
    children.hidden = !expanded;
    row.addEventListener("click", () => {
      const nowOpen = children.hidden;
      children.hidden = !nowOpen;
      item.setAttribute("aria-expanded", String(nowOpen));
      if (nowOpen) collapsed.delete(path);
      else collapsed.add(path);
      localStorage.setItem(collapsedKey(open.projectId), JSON.stringify([...collapsed]));
    });
    item.append(row, children);
    list.append(item);
  }
  const files = [...folder.files].sort((a, b) =>
    a.path === open.root ? -1 : b.path === open.root ? 1 : a.path.localeCompare(b.path),
  );
  for (const file of files) {
    const item = document.createElement("li");
    item.setAttribute("role", "treeitem");
    const row = document.createElement("button");
    row.className = "tree-row tree-file";
    row.style.setProperty("--depth", String(depth));
    row.title = file.editable ? file.path : `${file.path} can't be edited here`;
    row.setAttribute("aria-current", String(file.path === open.current));
    const label = document.createElement("span");
    label.className = "tree-label";
    label.textContent = file.path.slice(prefix.length);
    row.append(icon(kind(file.path)), label);
    if (file.path === open.root) {
      const badge = document.createElement("span");
      badge.className = "tree-badge";
      badge.textContent = "main";
      row.append(badge);
    }
    if (open.edited.has(file.path)) {
      const dot = document.createElement("span");
      dot.className = "tree-edited";
      dot.title = "Edited on this Mac";
      row.append(dot);
    }
    if (file.editable) {
      row.addEventListener("click", () => open.select(file.path));
    } else {
      row.disabled = true;
    }
    item.append(row);
    list.append(item);
  }
  return list;
}

function attachTree() {
  body.querySelector(".file-tree")?.remove();
  if (!tree || currentId === null) return;
  const host = body.querySelector<HTMLElement>(`.nav-item[data-id="${currentId}"]`)?.parentElement;
  if (!host) return;
  const wrapper = document.createElement("div");
  wrapper.className = "file-tree";
  wrapper.setAttribute("aria-label", "Files");
  wrapper.append(renderFolder(buildFolders(tree.files), "", 0, tree, collapsedFolders(tree.projectId)));
  host.append(wrapper);
}

export function showFiles(open: Omit<FileTree, "projectId">) {
  if (currentId === null) return;
  tree = { ...open, projectId: currentId };
  attachTree();
}

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });

function age(iso: string): string {
  const seconds = (Date.parse(iso) - Date.now()) / 1000;
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["year", 31536000],
    ["month", 2592000],
    ["week", 604800],
    ["day", 86400],
    ["hour", 3600],
    ["minute", 60],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return relative.format(Math.round(seconds / size), unit);
  }
  return "just now";
}

function note(text: string, action?: { label: string; run: () => void }) {
  const paragraph = document.createElement("p");
  paragraph.className = "sidebar-note";
  paragraph.textContent = text;
  body.replaceChildren(paragraph);
  if (action) {
    const button = document.createElement("button");
    button.className = "primary";
    button.textContent = action.label;
    button.addEventListener("click", action.run);
    body.append(button);
  }
}

function showLoggedOut() {
  account.hidden = true;
  projects = [];
  note("Log in to open your Overleaf projects here.", {
    label: "Log in to Overleaf",
    run: () => void invoke("overleaf_login"),
  });
}

function markCurrent() {
  scratch.setAttribute("aria-current", String(currentId === null));
  for (const item of body.querySelectorAll<HTMLElement>(".nav-item")) {
    item.setAttribute("aria-current", String(item.dataset.id === currentId));
  }
}

function render() {
  account.hidden = false;
  const visible = projects
    .filter((p) => !p.trashed && !p.archived)
    .sort((a, b) => Date.parse(b.lastUpdated) - Date.parse(a.lastUpdated));
  if (visible.length === 0) {
    note("This account has no projects yet.");
    return;
  }
  const list = document.createElement("ul");
  list.className = "nav-list";
  for (const project of visible) {
    const item = document.createElement("li");
    const button = document.createElement("button");
    button.className = "nav-item";
    button.dataset.id = project.id;
    const name = document.createElement("span");
    name.className = "nav-name";
    name.textContent = project.name;
    const meta = document.createElement("span");
    meta.className = "nav-meta";
    const edited = age(project.lastUpdated);
    meta.textContent = project.owner ? `${project.owner}, ${edited}` : `Edited ${edited}`;
    button.append(name, meta);
    button.addEventListener("click", async () => {
      button.classList.add("loading");
      const previous = { id: currentId, tree };
      currentId = project.id;
      tree = null;
      if (!(await handlers.openProject(project))) {
        currentId = previous.id;
        tree = previous.tree;
      }
      markCurrent();
      attachTree();
      button.classList.remove("loading");
    });
    item.append(button);
    list.append(item);
  }
  body.replaceChildren(list);
  markCurrent();
  attachTree();
}

async function refresh() {
  if (projects.length === 0) note("Loading projects…");
  try {
    projects = await invoke<Project[]>("overleaf_projects");
    render();
  } catch (error) {
    if (String(error) === "logged-out") {
      showLoggedOut();
    } else {
      note(`Couldn't reach Overleaf: ${error}`, { label: "Try again", run: () => void refresh() });
    }
  }
}

function setSidebar(open: boolean) {
  document.body.classList.toggle("with-sidebar", open);
  toggle.setAttribute("aria-pressed", String(open));
  toggle.setAttribute("aria-label", open ? "Hide projects" : "Show projects");
  localStorage.setItem("uberleaf:sidebar", open ? "open" : "closed");
}

export function initProjects(given: Handlers) {
  handlers = given;
  setSidebar(localStorage.getItem("uberleaf:sidebar") !== "closed");
  toggle.addEventListener("click", () => setSidebar(!document.body.classList.contains("with-sidebar")));
  document.addEventListener("keydown", (event) => {
    if (event.metaKey && event.key === "\\") {
      event.preventDefault();
      setSidebar(!document.body.classList.contains("with-sidebar"));
    }
  });
  scratch.addEventListener("click", () => {
    currentId = null;
    tree = null;
    attachTree();
    markCurrent();
    handlers.openScratch();
  });
  logout.addEventListener("click", async () => {
    await invoke("overleaf_logout");
    showLoggedOut();
  });
  void listen<string | null>("overleaf-login", (event) => {
    if (event.payload) {
      note(`Login didn't finish: ${event.payload}`, { label: "Try again", run: () => void invoke("overleaf_login") });
    } else {
      void refresh();
    }
  });
  window.addEventListener("focus", () => {
    if (projects.length > 0) void refresh();
  });
  void refresh();
}
