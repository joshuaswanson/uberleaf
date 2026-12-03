export interface ProjectFile {
  path: string;
  editable: boolean;
}

export interface FileTree {
  projectId: string;
  projectName: string;
  files: ProjectFile[];
  root: string;
  current: string;
  edited: Set<string>;
  select: (path: string) => void;
  folders?: string[];
  actions?: FileActions;
}

/** Changes to the project's files on Overleaf; folders are paths, "" being the top. */
export interface FileActions {
  canEdit(): boolean;
  createDoc(folder: string, name: string): Promise<void>;
  createFolder(folder: string, name: string): Promise<void>;
  rename(path: string, name: string): Promise<void>;
  remove(path: string): Promise<void>;
  upload(folder: string, files: File[]): Promise<void>;
}

const pane = document.getElementById("files")!;
const title = document.getElementById("files-title")!;
const treeHost = document.getElementById("files-tree")!;

const ICONS = {
  chevron: '<path d="M6 4.5 9.5 8 6 11.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>',
  folder: '<g class="folder-closed"><path d="M1.75 4A1.25 1.25 0 0 1 3 2.75h3.1l1.5 1.5H13A1.25 1.25 0 0 1 14.25 5.5v6.75A1.25 1.25 0 0 1 13 13.5H3a1.25 1.25 0 0 1-1.25-1.25Z" fill="currentColor" fill-opacity=".5"/><path d="M1.75 6.4h12.5v5.85A1.25 1.25 0 0 1 13 13.5H3a1.25 1.25 0 0 1-1.25-1.25Z" fill="currentColor" fill-opacity=".9"/></g><g class="folder-open"><path d="M1.75 4A1.25 1.25 0 0 1 3 2.75h3.1l1.5 1.5H12A1.25 1.25 0 0 1 13.25 5.5V7H1.75Z" fill="currentColor" fill-opacity=".5"/><path d="M3.5 6.6h10.9a.6.6 0 0 1 .58.75l-1.3 5.2a1.25 1.25 0 0 1-1.2.95H2.4a.6.6 0 0 1-.58-.75l1.1-5.4a.9.9 0 0 1 .58-.75Z" fill="currentColor" fill-opacity=".9"/></g>',
  tex: '<path d="M4.75 1.75h4.5l3 3v8.5a1 1 0 0 1-1 1h-6.5a1 1 0 0 1-1-1v-10.5a1 1 0 0 1 1-1Z" fill="currentColor" fill-opacity=".14" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M9.25 1.75v2.5a.5.5 0 0 0 .5.5h2.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M6.6 7.6 9.4 11.9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>',
  bib: '<path d="M4.75 1.75h6.5a1 1 0 0 1 1 1v10.5a1 1 0 0 1-1 1h-6.5a1 1 0 0 1-1-1V2.75a1 1 0 0 1 1-1Z" fill="currentColor" fill-opacity=".14" stroke="currentColor" stroke-width="1.2"/><path d="M5.9 1.9v12.2" stroke="currentColor" stroke-width="1.1"/><path d="M8.25 1.75v4.6l1.25-.95 1.25.95v-4.6Z" fill="currentColor"/>',
  image: '<rect x="1.9" y="2.9" width="12.2" height="10.2" rx="1.6" fill="currentColor" fill-opacity=".14" stroke="currentColor" stroke-width="1.2"/><circle cx="10.6" cy="6.1" r="1.25" fill="currentColor"/><path d="M2.5 11.3 6 7.9l2.9 2.9 1.4-1.3 3.2 2.9v.4a.6.6 0 0 1-.6.6H3.1a.6.6 0 0 1-.6-.6Z" fill="currentColor" fill-opacity=".7"/>',
  pdf: '<path d="M4.75 1.75h4.5l3 3v8.5a1 1 0 0 1-1 1h-6.5a1 1 0 0 1-1-1v-10.5a1 1 0 0 1 1-1Z" fill="currentColor" fill-opacity=".14" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M9.25 1.75v2.5a.5.5 0 0 0 .5.5h2.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><rect x="5.6" y="8" width="4.8" height="3.6" rx=".8" fill="currentColor"/>',
  other: '<path d="M4.75 1.75h4.5l3 3v8.5a1 1 0 0 1-1 1h-6.5a1 1 0 0 1-1-1v-10.5a1 1 0 0 1 1-1Z" fill="currentColor" fill-opacity=".14" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M9.25 1.75v2.5a.5.5 0 0 0 .5.5h2.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M6.2 8.6h3.6M6.2 11h2.4" stroke="currentColor" stroke-width="1.1" stroke-linecap="round" stroke-opacity=".7"/>',
};

function icon(name: keyof typeof ICONS, className = "tree-icon"): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add(...className.split(" "));
  svg.innerHTML = ICONS[name];
  return svg;
}

function kind(path: string): keyof typeof ICONS {
  const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
  if (["tex", "ltx", "sty", "cls", "def", "cfg", "clo", "dtx", "tikz"].includes(ext)) return "tex";
  if (["bib", "bst", "bbx", "cbx"].includes(ext)) return "bib";
  if (ext === "pdf" || ext === "eps") return "pdf";
  if (["png", "jpg", "jpeg", "svg", "gif", "webp"].includes(ext)) return "image";
  return "other";
}

interface Folder {
  folders: Map<string, Folder>;
  files: ProjectFile[];
}

function buildFolders(files: ProjectFile[], folders: string[] = []): Folder {
  const top: Folder = { folders: new Map(), files: [] };
  const descend = (parts: string[]) => {
    let folder = top;
    for (const part of parts) {
      if (!folder.folders.has(part)) folder.folders.set(part, { folders: new Map(), files: [] });
      folder = folder.folders.get(part)!;
    }
    return folder;
  };
  for (const path of folders) {
    const parts = path.split("/");
    if (!parts.some((part) => part.startsWith("."))) descend(parts);
  }
  for (const file of files) {
    const parts = file.path.split("/");
    if (parts.some((part) => part.startsWith("."))) continue;
    descend(parts.slice(0, -1)).files.push(file);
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
    row.append(icon("chevron", "tree-chevron"), icon("folder", "tree-icon icon-folder"), label);
    const children = renderFolder(folder.folders.get(name)!, `${path}/`, depth + 1, open, collapsed);
    children.hidden = !expanded;
    attachActions(row, open, { path, folder: path, isFolder: true });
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
    const type = kind(file.path);
    row.append(icon(type, `tree-icon icon-${type}`), label);
    if (file.path === open.root) {
      const badge = document.createElement("span");
      badge.className = "tree-badge";
      badge.textContent = "main";
      row.append(badge);
    }
    if (open.edited.has(file.path)) {
      const dot = document.createElement("span");
      dot.className = "tree-edited";
      dot.title = "Not yet on Overleaf";
      row.append(dot);
    }
    if (file.editable) {
      row.addEventListener("click", () => open.select(file.path));
    } else {
      row.setAttribute("aria-disabled", "true");
    }
    attachActions(row, open, { path: file.path, folder: prefix.slice(0, -1), isFolder: false });
    item.append(row);
    list.append(item);
  }
  return list;
}


/** Shows the open project's files in their own column, or hides the column for the scratch document. */
export function showFiles(open: FileTree | null) {
  document.body.classList.toggle("with-files", open !== null);
  pane.hidden = open === null;
  if (!open) {
    treeHost.replaceChildren();
    return;
  }
  title.textContent = open.projectName;
  title.title = open.projectName;
  shown = open;
  showHeadActions(open);
  const collapsed = collapsedFolders(open.projectId);
  const parts = open.current.split("/").slice(0, -1);
  const ancestors = parts.map((_, i) => parts.slice(0, i + 1).join("/"));
  if (ancestors.some((folder) => collapsed.has(folder))) {
    for (const folder of ancestors) collapsed.delete(folder);
    localStorage.setItem(collapsedKey(open.projectId), JSON.stringify([...collapsed]));
  }
  treeHost.replaceChildren(renderFolder(buildFolders(open.files, open.folders), "", 0, open, collapsed));
  treeHost.querySelector('.tree-file[aria-current="true"]')?.scrollIntoView({ block: "nearest" });
}

let shown: FileTree | null = null;
const filesPane = document.getElementById("files-pane")!;

const ACTION_ICONS = {
  doc: '<path d="M4 2.5h5l3 3v8H4Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M8 7.5v4M6 9.5h4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>',
  folder: '<path d="M2 4.5c0-.8.7-1.5 1.5-1.5h2.8l1.4 1.5h4.8c.8 0 1.5.7 1.5 1.5v5.5c0 .8-.7 1.5-1.5 1.5h-9c-.8 0-1.5-.7-1.5-1.5Z" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 7v4M6 9h4" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>',
  upload: '<path d="M8 11V3.5M5 6.5l3-3 3 3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/><path d="M3 10.5v1.5c0 .6.4 1 1 1h8c.6 0 1-.4 1-1v-1.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>',
};

function actionButton(label: string, svg: string, run: () => void): HTMLButtonElement {
  const button = document.createElement("button");
  button.className = "files-action";
  button.setAttribute("aria-label", label);
  button.title = label;
  button.innerHTML = `<svg viewBox="0 0 16 16" width="15" height="15" aria-hidden="true">${svg}</svg>`;
  button.addEventListener("click", run);
  return button;
}

function showHeadActions(open: FileTree) {
  filesPane.querySelector(".files-actions")?.remove();
  const actions = open.actions;
  if (!actions?.canEdit()) return;
  const bar = document.createElement("div");
  bar.className = "files-actions";
  bar.append(
    actionButton("New file", ACTION_ICONS.doc, () => askName("", "", (name) => void actions.createDoc("", name))),
    actionButton("New folder", ACTION_ICONS.folder, () => askName("", "", (name) => void actions.createFolder("", name))),
    actionButton("Upload files", ACTION_ICONS.upload, () => pickFiles((files) => void actions.upload("", files))),
  );
  filesPane.append(bar);
}

function pickFiles(chosen: (files: File[]) => void) {
  const input = document.createElement("input");
  input.type = "file";
  input.multiple = true;
  input.addEventListener("change", () => {
    if (input.files?.length) chosen([...input.files]);
  });
  input.click();
}

/** An inline name field, at the top of a folder or in place of a row being renamed. */
function askName(folder: string, initial: string, done: (name: string) => void, replacing?: HTMLElement) {
  const field = document.createElement("input");
  field.className = "tree-input";
  field.value = initial;
  field.spellcheck = false;
  field.style.setProperty("--depth", String(folder === "" ? 0 : folder.split("/").length));
  let finished = false;
  const finish = (accept: boolean) => {
    if (finished) return;
    finished = true;
    const name = field.value.trim();
    field.remove();
    if (replacing) replacing.hidden = false;
    if (accept && name && name !== initial && !name.includes("/")) done(name);
  };
  field.addEventListener("keydown", (event) => {
    if (event.key === "Enter") finish(true);
    if (event.key === "Escape") finish(false);
  });
  field.addEventListener("blur", () => finish(true));
  if (replacing) {
    replacing.hidden = true;
    replacing.after(field);
  } else {
    const folderRow = [...treeHost.querySelectorAll<HTMLElement>(".tree-folder-row")].find((r) => r.dataset.path === folder);
    if (folderRow?.parentElement?.getAttribute("aria-expanded") === "false") folderRow.click();
    const list = folderRow?.nextElementSibling ?? treeHost.querySelector(".tree-level") ?? treeHost;
    list.prepend(field);
  }
  field.focus();
  const dot = initial.lastIndexOf(".");
  field.setSelectionRange(0, dot > 0 ? dot : initial.length);
}

let menu: HTMLElement | null = null;

function closeMenu() {
  menu?.remove();
  menu = null;
}

window.addEventListener("pointerdown", (event) => {
  if (menu && !menu.contains(event.target as Node)) closeMenu();
});
window.addEventListener("blur", closeMenu);

interface MenuItem {
  label: string;
  danger?: boolean;
  run: (item: HTMLButtonElement) => void;
}

function openMenu(x: number, y: number, items: MenuItem[]) {
  closeMenu();
  const element = document.createElement("div");
  element.className = "tree-menu";
  element.setAttribute("role", "menu");
  for (const { label, danger, run } of items) {
    const item = document.createElement("button");
    item.className = danger ? "tree-menu-item danger" : "tree-menu-item";
    item.setAttribute("role", "menuitem");
    item.textContent = label;
    item.addEventListener("click", () => run(item));
    element.append(item);
  }
  document.body.append(element);
  const box = element.getBoundingClientRect();
  element.style.left = `${Math.min(x, window.innerWidth - box.width - 8)}px`;
  element.style.top = `${Math.min(y, window.innerHeight - box.height - 8)}px`;
  menu = element;
}

function attachActions(row: HTMLElement, open: FileTree, target: { path: string; folder: string; isFolder: boolean }) {
  row.dataset.path = target.path;
  const actions = open.actions;
  if (!actions) return;
  const then = (run: () => void) => () => {
    closeMenu();
    run();
  };
  row.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    if (!actions.canEdit()) return;
    const name = target.path.slice(target.path.lastIndexOf("/") + 1);
    const items: MenuItem[] = [
      { label: "Rename", run: then(() => askName(target.folder, name, (to) => void actions.rename(target.path, to), row)) },
      {
        label: "Delete",
        danger: true,
        run: (item) => {
          if (item.dataset.armed) {
            closeMenu();
            void actions.remove(target.path);
          } else {
            item.dataset.armed = "true";
            item.textContent = `Delete ${name} from Overleaf`;
          }
        },
      },
    ];
    if (target.isFolder) {
      items.unshift(
        { label: "New file here", run: then(() => askName(target.path, "", (n) => void actions.createDoc(target.path, n))) },
        { label: "New folder here", run: then(() => askName(target.path, "", (n) => void actions.createFolder(target.path, n))) },
        { label: "Upload files here", run: then(() => pickFiles((files) => void actions.upload(target.path, files))) },
      );
    }
    openMenu(event.clientX, event.clientY, items);
  });
  if (target.isFolder) acceptDrops(row, target.path);
}

function acceptDrops(zone: HTMLElement, folder: string) {
  zone.addEventListener("dragover", (event) => {
    if (!shown?.actions?.canEdit() || !event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    event.stopPropagation();
    zone.classList.add("drop-target");
  });
  zone.addEventListener("dragleave", () => zone.classList.remove("drop-target"));
  zone.addEventListener("drop", (event) => {
    zone.classList.remove("drop-target");
    const files = [...(event.dataTransfer?.files ?? [])];
    if (!shown?.actions?.canEdit() || files.length === 0) return;
    event.preventDefault();
    event.stopPropagation();
    void shown.actions.upload(folder, files);
  });
}

acceptDrops(treeHost, "");
