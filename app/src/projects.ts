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

const panel = document.getElementById("projects")!;
const body = document.getElementById("projects-body")!;
const toggle = document.getElementById("projects-toggle")!;
const logout = document.getElementById("logout")!;

let onOpen: (project: Project) => void = () => {};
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

function message(text: string, action?: { label: string; run: () => void }) {
  const paragraph = document.createElement("p");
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
  logout.hidden = true;
  message("Log in with your Overleaf account to see your projects here. Overleaf's own login page opens in a separate window.", {
    label: "Log in to Overleaf",
    run: () => void invoke("overleaf_login"),
  });
}

function showList(projects: Project[]) {
  logout.hidden = false;
  const visible = projects
    .filter((p) => !p.trashed && !p.archived)
    .sort((a, b) => Date.parse(b.lastUpdated) - Date.parse(a.lastUpdated));
  if (visible.length === 0) {
    message("This account has no projects yet.");
    return;
  }
  const list = document.createElement("ul");
  list.className = "project-list";
  for (const project of visible) {
    const item = document.createElement("li");
    const button = document.createElement("button");
    button.setAttribute("aria-current", String(project.id === currentId));
    const name = document.createElement("span");
    name.className = "project-name";
    name.textContent = project.name;
    const meta = document.createElement("span");
    meta.className = "project-meta";
    const edited = `edited ${age(project.lastUpdated)}`;
    meta.textContent = project.owner ? `${project.owner}, ${edited}` : edited[0].toUpperCase() + edited.slice(1);
    button.append(name, meta);
    button.addEventListener("click", () => {
      currentId = project.id;
      onOpen(project);
    });
    item.append(button);
    list.append(item);
  }
  body.replaceChildren(list);
}

async function refresh() {
  message("Loading your projects…");
  try {
    showList(await invoke<Project[]>("overleaf_projects"));
  } catch (error) {
    if (String(error) === "logged-out") {
      showLoggedOut();
    } else {
      message(`Couldn't load your projects: ${error}`, { label: "Try again", run: () => void refresh() });
    }
  }
}

function setOpen(open: boolean) {
  panel.hidden = !open;
  toggle.setAttribute("aria-expanded", String(open));
  if (open) void refresh();
}

export function initProjects(open: (project: Project) => void) {
  onOpen = open;
  toggle.addEventListener("click", () => setOpen(panel.hidden));
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !panel.hidden) setOpen(false);
  });
  logout.addEventListener("click", async () => {
    await invoke("overleaf_logout");
    showLoggedOut();
  });
  void listen<string | null>("overleaf-login", (event) => {
    if (event.payload) {
      message(`Login didn't finish: ${event.payload}`, { label: "Try again", run: () => void invoke("overleaf_login") });
    } else {
      setOpen(true);
    }
  });
}

export function closeProjects() {
  setOpen(false);
}
