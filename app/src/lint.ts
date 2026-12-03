import type { EditorView } from "@codemirror/view";
import { lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";

export interface Problem {
  severity: "error" | "warning";
  file: string | null;
  line: number | null;
  message: string;
}

/** The engine always typesets the root document as `main.tex`, so that name means the root. */
export function projectPath(file: string | null, root: string, known: (path: string) => boolean): string | null {
  if (!file) return null;
  const clean = file.replace(/^\.\//, "");
  if (clean === "main.tex") return root;
  if (known(clean)) return clean;
  if (known(`${clean}.tex`)) return `${clean}.tex`;
  return null;
}

/** Marks the problems that belong to the open file in its text and gutter. */
export function showDiagnostics(view: EditorView, problems: Problem[], current: string, root: string, known: (path: string) => boolean) {
  const doc = view.state.doc;
  const diagnostics: Diagnostic[] = [];
  for (const problem of problems) {
    if (problem.line === null || projectPath(problem.file, root, known) !== current) continue;
    if (problem.line < 1 || problem.line > doc.lines) continue;
    const line = doc.line(problem.line);
    const indent = line.text.length - line.text.trimStart().length;
    const from = line.from + indent;
    diagnostics.push({ from, to: Math.max(from, line.to), severity: problem.severity, message: problem.message, source: "LaTeX" });
  }
  view.dispatch(setDiagnostics(view.state, diagnostics));
}

export const problemGutter = lintGutter();

function problemItem(problem: Problem, root: string, known: (path: string) => boolean, open: (path: string, line: number) => void): HTMLLIElement {
  const item = document.createElement("li");
  item.className = `problem is-${problem.severity}`;
  const path = projectPath(problem.file, root, known);
  const where = document.createElement("span");
  where.className = "problem-where";
  where.textContent = path ? `${path}${problem.line ? `:${problem.line}` : ""}` : problem.line ? `line ${problem.line}` : "";
  const message = document.createElement("span");
  message.className = "problem-message";
  message.textContent = problem.message;
  if (path && problem.line) {
    const button = document.createElement("button");
    button.append(message, where);
    button.addEventListener("click", () => open(path, problem.line!));
    item.append(button);
  } else {
    item.append(message, where);
  }
  return item;
}

let warningsOpen = false;

/** A strip of counts that unfolds into errors then warnings, each opening its file at its line; errors keep it unfolded. */

export function renderProblems(
  container: HTMLElement,
  problems: Problem[],
  root: string,
  known: (path: string) => boolean,
  open: (path: string, line: number) => void,
) {
  const errors = problems.filter((p) => p.severity === "error");
  const warnings = problems.filter((p) => p.severity === "warning");
  container.hidden = problems.length === 0;
  container.classList.toggle("has-errors", errors.length > 0);
  if (problems.length === 0) {
    container.replaceChildren();
    return;
  }
  const expanded = errors.length > 0 || warningsOpen;
  const head = document.createElement("button");
  head.className = "problems-head";
  head.setAttribute("aria-expanded", String(expanded));
  const counts: string[] = [];
  if (errors.length) counts.push(errors.length === 1 ? "1 error" : `${errors.length} errors`);
  if (warnings.length) counts.push(warnings.length === 1 ? "1 warning" : `${warnings.length} warnings`);
  const chevron = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  chevron.setAttribute("viewBox", "0 0 16 16");
  chevron.setAttribute("aria-hidden", "true");
  chevron.classList.add("problems-chevron");
  chevron.innerHTML = '<path d="M6 4.5 9.5 8 6 11.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>';
  const label = document.createElement("span");
  label.textContent = counts.join(", ");
  head.append(chevron, label);
  const list = document.createElement("ul");
  list.className = "problems-list";
  list.hidden = !expanded;
  list.append(...errors.map((p) => problemItem(p, root, known, open)), ...warnings.slice(0, 200).map((p) => problemItem(p, root, known, open)));
  head.addEventListener("click", () => {
    const next = list.hidden;
    list.hidden = !next;
    head.setAttribute("aria-expanded", String(next));
    if (errors.length === 0) warningsOpen = next;
  });
  container.replaceChildren(head, list);
}
