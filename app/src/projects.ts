import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { registerCommand, unregisterCommands } from "./commands";

export interface Project {
  id: string;
  name: string;
  owner: string;
  lastUpdated: string;
  accessLevel: string;
  archived: boolean;
  trashed: boolean;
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
      if (await handlers.openProject(project)) {
        currentId = project.id;
        markCurrent();
      }
      button.classList.remove("loading");
    });
    item.append(button);
    list.append(item);
  }
  body.replaceChildren(list);
  markCurrent();
}

async function refresh() {
  if (projects.length === 0) note("Loading projects…");
  try {
    projects = await invoke<Project[]>("overleaf_projects");
    render();
    registerProjectCommands();
  } catch (error) {
    if (String(error) === "logged-out") {
      showLoggedOut();
    } else {
      note(`Couldn't reach Overleaf: ${error}`, { label: "Try again", run: () => void refresh() });
    }
  }
}

function registerProjectCommands() {
  unregisterCommands("project.open.");
  for (const project of projects.filter((p) => !p.trashed && !p.archived)) {
    registerCommand({
      id: `project.open.${project.id}`,
      title: `Open Project: ${project.name}`,
      when: () => currentId !== project.id,
      run: () => body.querySelector<HTMLElement>(`.nav-item[data-id="${project.id}"]`)?.click(),
    });
  }
}

function setSidebar(open: boolean) {
  document.body.classList.toggle("with-sidebar", open);
  toggle.setAttribute("aria-pressed", String(open));
  toggle.setAttribute("aria-label", open ? "Hide projects" : "Show projects");
  toggle.title = `${open ? "Hide" : "Show"} projects (⌘\\)`;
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
  registerCommand({
    id: "view.sidebar",
    title: "Show or Hide Projects",
    shortcut: "⌘\\",
    run: () => setSidebar(!document.body.classList.contains("with-sidebar")),
  });
  registerCommand({ id: "project.scratch", title: "Open Scratch Document", when: () => currentId !== null, run: () => scratch.click() });
  registerCommand({ id: "overleaf.login", title: "Log In to Overleaf", when: () => account.hidden, run: () => void invoke("overleaf_login") });
  registerCommand({ id: "overleaf.logout", title: "Log Out of Overleaf", when: () => !account.hidden, run: () => logout.click() });
  registerCommand({ id: "overleaf.refresh", title: "Refresh Overleaf Projects", run: () => void refresh() });
  void refresh();
}
