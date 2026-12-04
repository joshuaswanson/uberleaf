import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { EditorView, basicSetup } from "codemirror";
import { EditorState, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type ViewUpdate } from "@codemirror/view";
import { StreamLanguage, syntaxHighlighting } from "@codemirror/language";
import { gotoLine, openSearchPanel } from "@codemirror/search";
import { stex } from "@codemirror/legacy-modes/mode/stex";
import sample from "./sample.tex?raw";
import { initProjects, type Project } from "./projects";
import { showFiles, type ProjectFile } from "./files";
import { findBar } from "./findbar";
import { findInSource, wordsAround } from "./sync";
import { byteOfIndex, indexOfByte, revealInPdf, sourceAtClick, wordOnLine } from "./pdfsync";
import { initPreview, resetPreview, showPdf } from "./preview";
import { initTheme, latexHighlight } from "./theme";
import { registerCommand } from "./commands";
import { initPalettes } from "./palette";
import { initProjectSearch } from "./projectsearch";
import { initOutline } from "./outlinepane";
import { workspaceChanged, type Workspace } from "./workspace";
import { latexAutocomplete } from "./complete";
import { latexHover } from "./hover";
import { problemGutter, renderProblems, showDiagnostics, type Problem } from "./lint";
import { spellCheck } from "./spell";
import { initWordCount, updateWordCount } from "./wordcount";
import { setWorkspace } from "./projectindex";
import { collab, collabExtensions, startCollab, type CollabHost } from "./collab";
import { setHistoryProject } from "./history";
import { initExport } from "./export";

interface Header {
  pages: number;
  resumedAfter: number;
  prints: string[];
  millis: number;
  errors: string[];
  problems?: Problem[];
}

interface OpenProject {
  id: string;
  name: string;
  root: string;
  files: ProjectFile[];
  texts: Map<string, string>;
  overleaf: Map<string, string>;
  edited: Set<string>;
  states: Map<string, EditorState>;
  current: string;
}

const status = document.getElementById("status")!;
const statusText = document.getElementById("status-text")!;
const problemsEl = document.getElementById("problems")!;
const desk = document.getElementById("desk")!;
const crumbProject = document.getElementById("crumb-project")!;
const crumbFile = document.getElementById("crumb-file")!;
const scratchKey = "uberleaf:draft";
let project: OpenProject | null = null;

/** Edits that haven't reached Overleaf yet, with the Overleaf text each began from. */
interface SavedEdit {
  base: string;
  text: string;
}

function editsKey(projectId: string) {
  return `uberleaf:edits:${projectId}`;
}

function savedEdits(projectId: string): Record<string, SavedEdit> {
  return JSON.parse(localStorage.getItem(editsKey(projectId)) ?? "{}");
}

function storeEdits(projectId: string, edits: Record<string, SavedEdit>) {
  localStorage.setItem(editsKey(projectId), JSON.stringify(edits));
}

function saveEdit(open: OpenProject, path: string, text: string) {
  const edits = savedEdits(open.id);
  edits[path] = { base: edits[path]?.base ?? open.overleaf.get(path) ?? "", text };
  storeEdits(open.id, edits);
  if (!open.edited.has(path)) {
    open.edited.add(path);
    refreshTree();
  }
}

const notice = document.getElementById("notice")!;

function showNotice(text: string, actions: { label: string; primary?: boolean; run: () => void }[]) {
  const message = document.createElement("span");
  message.className = "notice-text";
  message.textContent = text;
  const buttons = actions.map(({ label, primary, run }) => {
    const button = document.createElement("button");
    button.className = primary ? "notice-button primary-ish" : "notice-button";
    button.textContent = label;
    button.addEventListener("click", () => {
      notice.hidden = true;
      run();
    });
    return button;
  });
  notice.replaceChildren(message, ...buttons);
  notice.hidden = false;
}

function describe(paths: string[]): string {
  return paths.length === 1 ? paths[0] : `${paths.length} files you edited here`;
}

/** Offers a choice when Overleaf's copy of an edited file moved on since the edit began. */
function warnAboutNewerVersions(open: OpenProject, changed: string[]) {
  const verb = changed.length === 1 ? "has" : "have";
  showNotice(`${describe(changed)} ${verb} a newer version on Overleaf than the one you edited.`, [
    {
      label: "Use Overleaf's version",
      run: async () => {
        const edits = savedEdits(open.id);
        for (const path of changed) {
          delete edits[path];
          open.edited.delete(path);
          open.states.delete(path);
          const text = open.overleaf.get(path)!;
          open.texts.set(path, text);
          if (path !== open.root) await invoke("update_file", { path, text });
        }
        storeEdits(open.id, edits);
        if (project === open) {
          if (changed.includes(open.current)) {
            editor.setState(EditorState.create({ doc: open.texts.get(open.current)!, extensions }));
          }
          refreshTree();
          requestTypeset();
        }
      },
    },
    {
      label: "Keep mine",
      primary: true,
      run: () => {
        const edits = savedEdits(open.id);
        for (const path of changed) edits[path].base = open.overleaf.get(path)!;
        storeEdits(open.id, edits);
      },
    },
  ]);
}

const flash = StateEffect.define<{ from: number; to: number } | null>();

const flashField = StateField.define({
  create: () => Decoration.none,
  update(marks, transaction) {
    marks = marks.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (effect.is(flash)) {
        marks = effect.value
          ? Decoration.set([Decoration.mark({ class: "cm-jump-flash" }).range(effect.value.from, effect.value.to)])
          : Decoration.none;
      }
    }
    return marks;
  },
  provide: (field) => EditorView.decorations.from(field),
});

const extensions = [
  flashField,
  EditorView.domEventHandlers({
    mousedown(event, view) {
      if (!event.metaKey) return false;
      const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
      if (pos === null) return false;
      event.preventDefault();
      view.dispatch({ selection: { anchor: pos } });
      void revealCursor("jump", pos);
      return true;
    },
  }),
  basicSetup,
  findBar,
  latexAutocomplete,
  latexHover,
  problemGutter,
  spellCheck,
  StreamLanguage.define(stex),
  syntaxHighlighting(latexHighlight),
  EditorView.lineWrapping,
  EditorView.updateListener.of((update) => {
    if ((update.selectionSet || update.docChanged) && update.view.hasFocus) followCursor();
    if (update.docChanged) {
      void edited(update.state.doc.toString(), update);
      updateWordCount(update.state);
    }
    if (update.docChanged || update.selectionSet) workspaceChanged();
  }),
  collabExtensions,
];

const editor = new EditorView({
  doc: localStorage.getItem(scratchKey) ?? sample,
  extensions,
  parent: document.getElementById("editor")!,
});

const collabHost: CollabHost = {
  editor,
  extensions,
  project: () => project,
  savedEdits,
  storeEdits,
  showFile: (path) => showFile(path),
  refreshTree: () => refreshTree(),
  requestTypeset: () => requestTypeset(),
  setStatus: (text, kind) => setStatus(text, kind),
  hideNotice: () => (notice.hidden = true),
};

async function edited(text: string, update: ViewUpdate) {
  if (!project) {
    localStorage.setItem(scratchKey, text);
  } else {
    project.texts.set(project.current, text);
    if (!collab()?.local(project.current, update)) saveEdit(project, project.current, text);
    if (project.current !== project.root) {
      await invoke("update_file", { path: project.current, text });
    }
  }
  requestTypeset();
}

function rootSource(): string {
  return project ? project.texts.get(project.root)! : editor.state.doc.toString();
}

let latestRequest = 0;

function setStatus(text: string, kind: "" | "busy" | "failed" = "") {
  statusText.textContent = text;
  status.className = `status ${kind}`;
}

function decode(bytes: ArrayBuffer): { header: Header; pdf: Uint8Array } {
  const length = new DataView(bytes).getUint32(0, true);
  const header = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, length)));
  return { header, pdf: new Uint8Array(bytes, 4 + length) };
}

function jumpToLine(line: number) {
  const target = editor.state.doc.line(Math.min(Math.max(line, 1), editor.state.doc.lines));
  editor.dispatch({ selection: { anchor: target.from }, scrollIntoView: true });
  editor.focus();
}

let problems: Problem[] = [];

function currentPath(): string {
  return project ? project.current : "main.tex";
}

function rootPath(): string {
  return project ? project.root : "main.tex";
}

function knownFile(path: string): boolean {
  return project ? project.texts.has(path) : path === "main.tex";
}

function openAt(path: string, line: number) {
  if (project && path !== project.current) showFile(path);
  jumpToLine(line);
}

function showProblems(header: Header) {
  problems = header.problems ?? header.errors.map((message) => {
    const match = /^line (\d+): (.*)$/.exec(message);
    return { severity: "error", file: "main.tex", line: match ? Number(match[1]) : null, message: match ? match[2] : message };
  });
  renderProblems(problemsEl, problems, rootPath(), knownFile, openAt);
  showDiagnostics(editor, problems, currentPath(), rootPath(), knownFile);
}

function pageCount(pages: number): string {
  return pages === 1 ? "1 page" : `${pages} pages`;
}

/** The request whose result is on screen; any newer result may replace it, even if newer requests are still running. */
let shownRequest = 0;

/**
 * Each edit starts a run at once; the typesetter abandons the one it replaces at its next page,
 * after sending the page being edited, so holding down a key still shows every page it reaches.
 */
async function requestTypeset() {
  const request = ++latestRequest;
  const current = () => request === latestRequest;
  const newest = () => request >= shownRequest;
  const pages = new Channel<ArrayBuffer>((bytes) => {
    if (!newest()) return;
    shownRequest = request;
    const { header, pdf } = decode(bytes);
    if (current()) setStatus(`${pageCount(header.pages)} so far…`, "busy");
    void showPdf(pdf, header.prints, true);
  });
  try {
    const bytes = await invoke<ArrayBuffer>("typeset", { source: rootSource(), pages });
    if (!newest()) return;
    shownRequest = request;
    const { header, pdf } = decode(bytes);
    showProblems(header);
    await showPdf(pdf, header.prints);
    if (!current()) return;
    if (editor.hasFocus) followCursor();
    setStatus(`${pageCount(header.pages)} in ${header.millis.toFixed(0)} ms`, header.errors.length ? "failed" : "");
  } catch (error) {
    if (current() && String(error) !== "superseded") {
      setStatus(String(error).split("\n")[0], "failed");
    }
  }
}

void listen<string>("typesetter-status", (event) => setStatus(event.payload, "busy"));

function showFile(path: string) {
  if (!project) return;
  project.states.set(project.current, editor.state);
  project.current = path;
  editor.setState(project.states.get(path) ?? EditorState.create({ doc: project.texts.get(path) ?? "", extensions }));
  crumbFile.textContent = path;
  refreshTree();
  workspaceChanged();
  showDiagnostics(editor, problems, currentPath(), rootPath(), knownFile);
  updateWordCount();
  collab()?.fileShown();
}

function refreshTree() {
  if (!project) return;
  const { id, name, files, root, current, edited } = project;
  const live = collab();
  const sync = live ? { folders: live.folders(), actions: live.actions } : {};
  showFiles({ projectId: id, projectName: name, files, root, current, edited, select: showFile, ...sync });
}

function startDocument(name: string, file: string, source: string) {
  crumbProject.textContent = name;
  crumbFile.textContent = file;
  resetPreview();
  shownRequest = latestRequest + 1;
  editor.setState(EditorState.create({ doc: source, extensions }));
  problems = [];
  updateWordCount();
  requestTypeset();
  workspaceChanged();
}

async function openProject(chosen: Project): Promise<boolean> {
  setStatus(`Downloading ${chosen.name}`, "busy");
  try {
    const opened = await invoke<{ root: string; files: { path: string; text: string | null }[] }>("open_project", {
      id: chosen.id,
    });
    notice.hidden = true;
    const overleaf = new Map(opened.files.filter((f) => f.text !== null).map((f) => [f.path, f.text!]));
    const texts = new Map(overleaf);
    const edits = savedEdits(chosen.id);
    const changed: string[] = [];
    for (const [path, stored] of Object.entries(edits)) {
      if (!overleaf.has(path)) continue;
      const edit = typeof stored === "string" ? { base: overleaf.get(path)!, text: stored as string } : stored;
      edits[path] = edit;
      texts.set(path, edit.text);
      if (edit.base !== overleaf.get(path)) changed.push(path);
      if (path !== opened.root) await invoke("update_file", { path, text: edit.text });
    }
    storeEdits(chosen.id, edits);
    const files = opened.files.map((f) => ({ path: f.path, editable: f.text !== null }));
    project = {
      id: chosen.id,
      name: chosen.name,
      root: opened.root,
      files,
      texts,
      overleaf,
      edited: new Set(Object.keys(edits).filter((path) => overleaf.has(path))),
      states: new Map(),
      current: opened.root,
    };
    startDocument(chosen.name, opened.root, texts.get(opened.root)!);
    refreshTree();
    if (changed.length > 0) warnAboutNewerVersions(project, changed);
    startCollab(collabHost, project);
    setHistoryProject(chosen.id, (path) => setStatus(`Restored ${path}`));
    return true;
  } catch (error) {
    setStatus(`Couldn't open ${chosen.name}: ${error}`, "failed");
    return false;
  }
}

async function openScratch() {
  await invoke("close_project");
  project = null;
  startCollab(collabHost, null);
  setHistoryProject(null);
  notice.hidden = true;
  showFiles(null);
  startDocument("Scratch", "main.tex", localStorage.getItem(scratchKey) ?? sample);
}

/** Double-clicking a word in the PDF moves the editor to where that word is written. */
/** The engine's name for the file in the editor: the root document is always typeset as main.tex. */
function engineName(): string {
  return project && project.current !== project.root ? project.current : "main.tex";
}

function editorPath(engineFile: string): string | null {
  const name = engineFile.replace(/^\.\//, "");
  if (!project) return name === "main.tex" ? "main.tex" : null;
  if (name === "main.tex") return project.root;
  return project.texts.has(name) ? name : null;
}

function sourceText(path: string): string {
  return project && path !== project.current ? project.texts.get(path)! : editor.state.doc.toString();
}


/** Double-clicking text in the PDF moves the editor to the source the engine typeset it from. */
async function jumpToSource(event: MouseEvent) {
  const around = wordsAround(event.clientX, event.clientY);
  const exact = await sourceAtClick(event).catch(() => null);
  const path = exact && editorPath(exact.file);
  if (exact && path !== null) {
    const lines = sourceText(path).split("\n");
    const lineIndex = Math.min(Math.max(exact.line, 1), lines.length) - 1;
    const lineText = lines[lineIndex];
    const lineStart = lines.slice(0, lineIndex).reduce((sum, l) => sum + l.length + 1, 0);
    const column = exact.column === null ? 0 : indexOfByte(lineText, exact.column);
    const word = wordOnLine(lineText, column, around ? around.context[around.clicked] : null);
    reveal(path, lineStart + (word ? word.from : column), lineStart + (word ? word.to : column));
    return;
  }
  if (!around) return;
  const files = project ? project.texts : new Map([["main.tex", editor.state.doc.toString()]]);
  const spot = findInSource(files, around.context, around.clicked, project?.current ?? "main.tex");
  if (!spot) {
    setStatus("Couldn't find that text in the source", "failed");
    return;
  }
  reveal(spot.path, spot.from, spot.to);
}

/** Opens `path` if needed, selects `from`..`to`, centres it and flashes it. */
function reveal(path: string, from: number, to = from) {
  if (project && path !== project.current) showFile(path);
  const length = editor.state.doc.length;
  const range = { from: Math.min(from, length), to: Math.min(to, length) };
  editor.dispatch({
    selection: { anchor: range.from, head: range.to },
    effects: [EditorView.scrollIntoView(range.from, { y: "center" }), ...(range.to > range.from ? [flash.of(range)] : [])],
  });
  editor.focus();
  if (range.to > range.from) window.setTimeout(() => editor.dispatch({ effects: flash.of(null) }), 1200);
}

/** Changes only the part of `before` that differs from `after`, so the cursor and undo stay sensible. */
function minimalChange(before: string, after: string) {
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let end = 0;
  while (end < before.length - start && end < after.length - start && before[before.length - 1 - end] === after[after.length - 1 - end]) end++;
  return { from: start, to: before.length - end, insert: after.slice(start, after.length - end) };
}

/** Rewrites a whole file through the same path as typing, so it is saved and typeset. */
function replaceFile(path: string, text: string) {
  if (!project || path === project.current) {
    editor.dispatch({ changes: minimalChange(editor.state.doc.toString(), text) });
    return;
  }
  project.texts.set(path, text);
  project.states.delete(path);
  if (!collab()?.localText(path, text)) saveEdit(project, path, text);
  if (path === project.root) requestTypeset();
  else void invoke("update_file", { path, text }).then(requestTypeset);
  workspaceChanged();
}

const workspace: Workspace = {
  files: () => (project ? project.texts : new Map([["main.tex", editor.state.doc.toString()]])),
  root: () => project?.root ?? "main.tex",
  current: () => project?.current ?? "main.tex",
  cursor: () => editor.state.selection.main.head,
  isProject: () => project !== null,
  reveal,
  replaceFile,
};

registerCommand({ id: "editor.find", title: "Find in This File", shortcut: "⌘F", run: () => (editor.focus(), openSearchPanel(editor)) });
registerCommand({ id: "editor.goto-line", title: "Go to Line", shortcut: "⌥⌘G", run: () => (editor.focus(), gotoLine(editor)) });
registerCommand({ id: "editor.focus", title: "Focus the Editor", run: () => editor.focus() });
initTheme();
initPalettes(workspace);
initProjectSearch(workspace);
initOutline(workspace);


/** Shows the PDF location of the cursor, or of `pos`. */
function revealCursor(mode: "jump" | "follow", pos = editor.state.selection.main.head) {
  const line = editor.state.doc.lineAt(pos);
  return revealInPdf(engineName(), line.number, byteOfIndex(line.text, pos - line.from), mode);
}

let followTimer = 0;
function followCursor() {
  window.clearTimeout(followTimer);
  followTimer = window.setTimeout(() => void revealCursor("follow"), 350);
}

desk.addEventListener("dblclick", (event) => void jumpToSource(event));

setWorkspace(() =>
  project
    ? { files: project.texts, paths: project.files.map((f) => f.path), root: project.root, current: project.current }
    : { files: new Map([["main.tex", editor.state.doc.toString()]]), paths: ["main.tex"], root: "main.tex", current: "main.tex" },
);
initWordCount();
updateWordCount();

initPreview();
initExport(() => crumbProject.textContent ?? "document", (message) => setStatus(message));
initProjects({ openProject, openScratch: () => void openScratch() });

setStatus("Preparing LaTeX, about half a minute on first launch", "busy");
requestTypeset();
