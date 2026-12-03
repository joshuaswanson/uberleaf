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
}

const pane = document.getElementById("files")!;
const title = document.getElementById("files-title")!;
const treeHost = document.getElementById("files-tree")!;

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
  const collapsed = collapsedFolders(open.projectId);
  const parts = open.current.split("/").slice(0, -1);
  const ancestors = parts.map((_, i) => parts.slice(0, i + 1).join("/"));
  if (ancestors.some((folder) => collapsed.has(folder))) {
    for (const folder of ancestors) collapsed.delete(folder);
    localStorage.setItem(collapsedKey(open.projectId), JSON.stringify([...collapsed]));
  }
  treeHost.replaceChildren(renderFolder(buildFolders(open.files), "", 0, open, collapsed));
  treeHost.querySelector('.tree-file[aria-current="true"]')?.scrollIntoView({ block: "nearest" });
}
