import { invoke } from "@tauri-apps/api/core";
import { EditorView, basicSetup } from "codemirror";
import { StreamLanguage } from "@codemirror/language";
import { stex } from "@codemirror/legacy-modes/mode/stex";
import * as pdfjs from "pdfjs-dist";
import pdfWorker from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import sample from "./sample.tex?raw";
import { closeProjects, initProjects, type Project } from "./projects";

pdfjs.GlobalWorkerOptions.workerSrc = pdfWorker;

interface Header {
  pages: number;
  resumedAfter: number;
  millis: number;
  errors: string[];
}

const status = document.getElementById("status")!;
const pagesEl = document.getElementById("pages")!;
const problemsEl = document.getElementById("problems")!;
const desk = document.getElementById("desk")!;
const fileEl = document.getElementById("file")!;
let draftKey = "uberleaf:draft";

const editor = new EditorView({
  doc: localStorage.getItem(draftKey) ?? sample,
  extensions: [
    basicSetup,
    StreamLanguage.define(stex),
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
  status.textContent = text;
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

async function openProject(project: Project) {
  setStatus(`Downloading ${project.name}`, "busy");
  try {
    const opened = await invoke<{ root: string; source: string }>("open_project", { id: project.id });
    draftKey = `uberleaf:draft:${project.id}`;
    fileEl.textContent = `${project.name} / ${opened.root}`;
    fileEl.title = "Edits stay on this Mac until syncing with Overleaf is built";
    shownPages = 0;
    closeProjects();
    editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: opened.source } });
  } catch (error) {
    setStatus(`Couldn't open ${project.name}: ${error}`, "failed");
  }
}

initProjects((project) => void openProject(project));

setStatus("Preparing LaTeX (the first launch builds the format, about half a minute)", "busy");
void typeset();
