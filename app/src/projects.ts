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
  files: ProjectFile[];
  current: string;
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

function fileName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

/** Folders first, then files, each alphabetically, indented by depth. */
function treeRows(files: ProjectFile[]): { label: string; depth: number; file?: ProjectFile }[] {
  const rows: { label: string; depth: number; file?: ProjectFile }[] = [];
  const walk = (prefix: string, depth: number) => {
    const here = files.filter((f) => f.path.startsWith(prefix));
    const folders = [...new Set(here.map((f) => f.path.slice(prefix.length)).filter((p) => p.includes("/")).map((p) => p.split("/")[0]))].sort();
    for (const folder of folders) {
      rows.push({ label: folder, depth });
      walk(`${prefix}${folder}/`, depth + 1);
    }
    for (const file of here.filter((f) => !f.path.slice(prefix.length).includes("/")).sort((a, b) => a.path.localeCompare(b.path))) {
      rows.push({ label: fileName(file.path), depth, file });
    }
  };
  walk("", 0);
  return rows;
}

function attachTree() {
  body.querySelector(".file-tree")?.remove();
  if (!tree || currentId === null) return;
  const host = body.querySelector<HTMLElement>(`.nav-item[data-id="${currentId}"]`)?.parentElement;
  if (!host) return;
  const list = document.createElement("ul");
  list.className = "file-tree";
  list.setAttribute("aria-label", "Files");
  for (const row of treeRows(tree.files)) {
    const item = document.createElement("li");
    item.style.setProperty("--depth", String(row.depth));
    if (!row.file) {
      item.className = "tree-folder";
      item.textContent = row.label;
    } else {
      const button = document.createElement("button");
      button.className = "tree-file";
      button.textContent = row.label;
      button.title = row.file.path;
      button.setAttribute("aria-current", String(row.file.path === tree.current));
      if (row.file.editable) {
        const path = row.file.path;
        button.addEventListener("click", () => tree?.select(path));
      } else {
        button.disabled = true;
      }
      item.append(button);
    }
    list.append(item);
  }
  host.append(list);
}

export function showFiles(files: ProjectFile[], current: string, select: (path: string) => void) {
  tree = { files, current, select };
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
      tree = null;
      if (await handlers.openProject(project)) {
        currentId = project.id;
        markCurrent();
        attachTree();
      }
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
