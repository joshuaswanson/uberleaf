import { invoke } from "@tauri-apps/api/core";
import { EditorView, basicSetup } from "codemirror";
import { EditorState, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type ViewUpdate } from "@codemirror/view";
import { HighlightStyle, StreamLanguage, syntaxHighlighting } from "@codemirror/language";
import { tags } from "@lezer/highlight";
import { stex } from "@codemirror/legacy-modes/mode/stex";
import sample from "./sample.tex?raw";
import { initProjects, type Project } from "./projects";
import { showFiles, type ProjectFile } from "./files";
import { findBar } from "./findbar";
import { findInSource, wordsAround } from "./sync";
import { initPreview, resetPreview, showPdf } from "./preview";
import { collab, collabExtensions, startCollab, type CollabHost } from "./collab";
import { setHistoryProject } from "./history";

interface Header {
  pages: number;
  resumedAfter: number;
  millis: number;
  errors: string[];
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

const latexHighlight = HighlightStyle.define([
  { tag: tags.tagName, color: "#2a6f50" },
  { tag: tags.keyword, color: "#8c4a6e" },
  { tag: [tags.bracket, tags.paren, tags.squareBracket, tags.brace], color: "#8a93a3" },
  { tag: tags.comment, color: "#9aa1ad", fontStyle: "italic" },
  { tag: [tags.atom, tags.string], color: "#8a6a2c" },
  { tag: tags.number, color: "#b45f06" },
  { tag: tags.variableName, color: "#5b5f9e" },
  { tag: tags.invalid, color: "#b42318" },
]);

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
  basicSetup,
  findBar,
  StreamLanguage.define(stex),
  syntaxHighlighting(latexHighlight),
  EditorView.lineWrapping,
  EditorView.updateListener.of((update) => {
    if (update.docChanged) void edited(update.state.doc.toString(), update);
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

let inFlight = false;
let pending = false;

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

function showProblems(errors: string[]) {
  problemsEl.replaceChildren(
    ...errors.map((message) => {
      const item = document.createElement("li");
      const match = /^line (\d+): (.*)$/.exec(message);
      if (match) {
        const button = document.createElement("button");
        button.textContent = `Line ${match[1]}: ${match[2]}`;
        button.addEventListener("click", () => jumpToLine(Number(match[1])));
        item.append(button);
      } else {
        item.textContent = message;
      }
      return item;
    }),
  );
  problemsEl.hidden = errors.length === 0;
}

async function typeset() {
  inFlight = true;
  pending = false;
  try {
    const bytes = await invoke<ArrayBuffer>("typeset", { source: rootSource() });
    const { header, pdf } = decode(bytes);
    showProblems(header.errors);
    await showPdf(pdf, header.resumedAfter);
    const pages = header.pages === 1 ? "1 page" : `${header.pages} pages`;
    setStatus(`${pages} in ${header.millis.toFixed(0)} ms`, header.errors.length ? "failed" : "");
  } catch (error) {
    if (String(error) !== "superseded") {
      setStatus(String(error).split("\n")[0], "failed");
    }
  } finally {
    inFlight = false;
    if (pending) void typeset();
  }
}

function requestTypeset() {
  if (inFlight) {
    pending = true;
  } else {
    void typeset();
  }
}

function showFile(path: string) {
  if (!project) return;
  project.states.set(project.current, editor.state);
  project.current = path;
  editor.setState(project.states.get(path) ?? EditorState.create({ doc: project.texts.get(path) ?? "", extensions }));
  crumbFile.textContent = path;
  refreshTree();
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
  editor.setState(EditorState.create({ doc: source, extensions }));
  requestTypeset();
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
function jumpToSource(event: MouseEvent) {
  const around = wordsAround(event.clientX, event.clientY);
  if (!around) return;
  const files = project ? project.texts : new Map([["main.tex", editor.state.doc.toString()]]);
  const spot = findInSource(files, around.context, around.clicked, project?.current ?? "main.tex");
  if (!spot) {
    setStatus("Couldn't find that text in the source", "failed");
    return;
  }
  if (project && spot.path !== project.current) showFile(spot.path);
  editor.dispatch({
    selection: { anchor: spot.from, head: spot.to },
    effects: [EditorView.scrollIntoView(spot.from, { y: "center" }), flash.of(spot)],
  });
  editor.focus();
  window.setTimeout(() => editor.dispatch({ effects: flash.of(null) }), 1200);
}

desk.addEventListener("dblclick", jumpToSource);

initPreview();
initProjects({ openProject, openScratch: () => void openScratch() });

setStatus("Preparing LaTeX, about half a minute on first launch", "busy");
requestTypeset();
