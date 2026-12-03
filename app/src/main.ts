import { invoke } from "@tauri-apps/api/core";
import { EditorView, basicSetup } from "codemirror";
import { HighlightStyle, StreamLanguage, syntaxHighlighting } from "@codemirror/language";
import { tags } from "@lezer/highlight";
import { stex } from "@codemirror/legacy-modes/mode/stex";
import * as pdfjs from "pdfjs-dist";
import pdfWorker from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import sample from "./sample.tex?raw";
import { initProjects, type Project } from "./projects";

pdfjs.GlobalWorkerOptions.workerSrc = pdfWorker;

interface Header {
  pages: number;
  resumedAfter: number;
  millis: number;
  errors: string[];
}

const status = document.getElementById("status")!;
const statusText = document.getElementById("status-text")!;
const pagesEl = document.getElementById("pages")!;
const problemsEl = document.getElementById("problems")!;
const desk = document.getElementById("desk")!;
const crumbProject = document.getElementById("crumb-project")!;
const crumbFile = document.getElementById("crumb-file")!;
const scratchKey = "uberleaf:draft";
let draftKey = scratchKey;

const latexHighlight = HighlightStyle.define([
  { tag: tags.tagName, color: "#2443c4" },
  { tag: tags.keyword, color: "#a0377a" },
  { tag: [tags.bracket, tags.paren, tags.squareBracket, tags.brace], color: "#8a93a3" },
  { tag: tags.comment, color: "#9aa1ad", fontStyle: "italic" },
  { tag: [tags.atom, tags.string], color: "#0f7a6b" },
  { tag: tags.number, color: "#b45f06" },
  { tag: tags.variableName, color: "#6b3fc4" },
  { tag: tags.invalid, color: "#b42318" },
]);

const editor = new EditorView({
  doc: localStorage.getItem(draftKey) ?? sample,
  extensions: [
    basicSetup,
    StreamLanguage.define(stex),
    syntaxHighlighting(latexHighlight),
    EditorView.lineWrapping,
    EditorView.updateListener.of((update) => {
      if (update.docChanged) {
        localStorage.setItem(draftKey, update.state.doc.toString());
        requestTypeset();
      }
    }),
  ],
  parent: document.getElementById("editor")!,
});

let inFlight = false;
let pending = false;
let shownPages = 0;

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

async function renderPage(doc: pdfjs.PDFDocumentProxy, number: number): Promise<HTMLCanvasElement> {
  const page = await doc.getPage(number);
  const width = Math.min(desk.clientWidth - 48, 900);
  const base = page.getViewport({ scale: 1 });
  const scale = width / base.width;
  const ratio = window.devicePixelRatio || 1;
  const viewport = page.getViewport({ scale: scale * ratio });
  const canvas = document.createElement("canvas");
  canvas.className = "page";
  canvas.width = Math.floor(viewport.width);
  canvas.height = Math.floor(viewport.height);
  canvas.style.width = `${Math.floor(viewport.width / ratio)}px`;
  canvas.style.height = `${Math.floor(viewport.height / ratio)}px`;
  canvas.setAttribute("aria-label", `Page ${number}`);
  await page.render({ canvasContext: canvas.getContext("2d")!, viewport }).promise;
  return canvas;
}

/** Pages up to the one typesetting resumed after are unchanged, so only later ones are redrawn. */
async function showPdf(pdf: Uint8Array, header: Header) {
  const doc = await pdfjs.getDocument({ data: pdf }).promise;
  const firstChanged = shownPages === 0 ? 1 : header.resumedAfter + 1;
  const fresh = await Promise.all(
    Array.from({ length: Math.max(doc.numPages - firstChanged + 1, 0) }, (_, i) => renderPage(doc, firstChanged + i)),
  );
  const existing = Array.from(pagesEl.children).slice(0, firstChanged - 1);
  pagesEl.replaceChildren(...existing, ...fresh);
  shownPages = doc.numPages;
  await doc.destroy();
}

async function typeset() {
  inFlight = true;
  pending = false;
  try {
    const bytes = await invoke<ArrayBuffer>("typeset", { source: editor.state.doc.toString() });
    const { header, pdf } = decode(bytes);
    showProblems(header.errors);
    await showPdf(pdf, header);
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

function showDocument(project: string, file: string, source: string) {
  crumbProject.textContent = project;
  crumbFile.textContent = file;
  shownPages = 0;
  editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: source } });
  editor.scrollDOM.scrollTop = 0;
  desk.scrollTop = 0;
}

async function openProject(project: Project): Promise<boolean> {
  setStatus(`Downloading ${project.name}`, "busy");
  try {
    const opened = await invoke<{ root: string; source: string }>("open_project", { id: project.id });
    draftKey = `uberleaf:draft:${project.id}`;
    showDocument(project.name, opened.root, opened.source);
    return true;
  } catch (error) {
    setStatus(`Couldn't open ${project.name}: ${error}`, "failed");
    return false;
  }
}

async function openScratch() {
  await invoke("close_project");
  draftKey = scratchKey;
  showDocument("Scratch", "main.tex", localStorage.getItem(scratchKey) ?? sample);
}

initProjects({ openProject, openScratch: () => void openScratch() });

setStatus("Preparing LaTeX, about half a minute on first launch", "busy");
void typeset();
