import { registerCommand } from "./commands";
import { ICONS, openOverlay, svgIcon } from "./overlay";
import { replaceInFiles, searchFiles, type Hit, type SearchOptions } from "./search";
import type { Workspace } from "./workspace";

const CONTEXT = 48;

let remembered: SearchOptions & { replace: string; replaceOpen: boolean } = {
  text: "",
  caseSensitive: false,
  wholeWord: false,
  regexp: false,
  replace: "",
  replaceOpen: false,
};

function toggle(text: string, label: string, pressed: boolean, change: (on: boolean) => void): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "find-toggle";
  button.textContent = text;
  button.title = label;
  button.setAttribute("aria-label", label);
  button.setAttribute("aria-pressed", String(pressed));
  button.addEventListener("mousedown", (event) => event.preventDefault());
  button.addEventListener("click", () => {
    const on = button.getAttribute("aria-pressed") !== "true";
    button.setAttribute("aria-pressed", String(on));
    change(on);
  });
  return button;
}

/** The line around a hit, trimmed to keep the match in view, with the match marked. */
function preview(hit: Hit): DocumentFragment {
  const start = hit.from - hit.lineFrom;
  const end = hit.to - hit.lineFrom;
  const line = hit.lineText;
  const from = Math.max(0, start - CONTEXT);
  const before = (from > 0 ? "…" : "") + line.slice(from, start).trimStart();
  const after = line.slice(end, end + CONTEXT * 2);
  const fragment = document.createDocumentFragment();
  const mark = document.createElement("mark");
  mark.textContent = line.slice(start, end);
  fragment.append(before, mark, after);
  return fragment;
}

export function openProjectSearch(workspace: Workspace) {
  const overlay = openOverlay("project-search");
  const panel = overlay.panel;
  panel.setAttribute("aria-label", "Search the project");

  const findRow = document.createElement("div");
  findRow.className = "find-row";
  const field = document.createElement("label");
  field.className = "overlay-field";
  const input = document.createElement("input");
  input.className = "overlay-input";
  input.placeholder = "Search the project";
  input.setAttribute("aria-label", "Search the project");
  input.spellcheck = false;
  input.value = remembered.text;
  const count = document.createElement("span");
  count.className = "find-count";
  count.setAttribute("aria-live", "polite");
  field.append(svgIcon(ICONS.search, "overlay-field-icon"), input, count);

  const replaceRow = document.createElement("div");
  replaceRow.className = "find-row";
  replaceRow.hidden = !remembered.replaceOpen;
  const replaceField = document.createElement("label");
  replaceField.className = "overlay-field";
  const replaceInput = document.createElement("input");
  replaceInput.className = "overlay-input";
  replaceInput.placeholder = "Replace with";
  replaceInput.setAttribute("aria-label", "Replace with");
  replaceInput.spellcheck = false;
  replaceInput.value = remembered.replace;
  replaceField.append(replaceInput);
  const replaceAll = document.createElement("button");
  replaceAll.type = "button";
  replaceAll.className = "find-action";
  replaceRow.append(replaceField, replaceAll);

  const showReplace = document.createElement("button");
  showReplace.type = "button";
  showReplace.className = "find-icon";
  showReplace.title = "Replace";
  showReplace.setAttribute("aria-label", "Show replace");
  showReplace.setAttribute("aria-pressed", String(remembered.replaceOpen));
  showReplace.append(
    svgIcon('<path d="M3 5.5h8.5L9.5 3.5M13 10.5H4.5l2 2" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>'),
  );
  showReplace.addEventListener("click", () => {
    remembered.replaceOpen = replaceRow.hidden;
    replaceRow.hidden = !replaceRow.hidden;
    showReplace.setAttribute("aria-pressed", String(!replaceRow.hidden));
    (replaceRow.hidden ? input : replaceInput).focus();
  });

  findRow.append(
    field,
    toggle("Aa", "Match case", remembered.caseSensitive, (on) => ((remembered.caseSensitive = on), run())),
    toggle("W", "Whole word", remembered.wholeWord, (on) => ((remembered.wholeWord = on), run())),
    toggle(".*", "Regular expression", remembered.regexp, (on) => ((remembered.regexp = on), run())),
    showReplace,
  );

  const results = document.createElement("div");
  results.className = "search-results";
  results.setAttribute("role", "listbox");
  panel.append(findRow, replaceRow, results);

  let hits: { path: string; hit: Hit; row: HTMLElement }[] = [];
  let active = -1;
  let total = 0;
  let fileCount = 0;

  const setActive = (index: number) => {
    hits[active]?.row.setAttribute("aria-selected", "false");
    active = index;
    const target = hits[active];
    if (!target) return;
    target.row.setAttribute("aria-selected", "true");
    target.row.scrollIntoView({ block: "nearest" });
  };

  const jump = (index: number) => {
    const target = hits[index];
    if (!target) return;
    overlay.close();
    workspace.reveal(target.path, target.hit.from, target.hit.to);
  };

  const updateReplaceLabel = () => {
    replaceAll.disabled = total === 0;
    replaceAll.textContent = total === 0 ? "Replace all" : `Replace ${total} in ${fileCount} ${fileCount === 1 ? "file" : "files"}`;
  };

  function run() {
    remembered.text = input.value;
    const found = searchFiles(workspace.files(), remembered);
    results.replaceChildren();
    hits = [];
    active = -1;
    total = found.total;
    fileCount = found.results.length;
    field.classList.toggle("no-match", Boolean(input.value) && total === 0);
    count.textContent = !input.value ? "" : total === 0 ? "No results" : `${total}${found.capped ? "+" : ""} in ${fileCount} ${fileCount === 1 ? "file" : "files"}`;
    updateReplaceLabel();
    for (const file of found.results) {
      const group = document.createElement("section");
      group.className = "search-file";
      const head = document.createElement("button");
      head.type = "button";
      head.className = "search-file-head";
      head.setAttribute("aria-expanded", "true");
      const name = document.createElement("span");
      name.className = "search-file-name";
      name.textContent = file.path.slice(file.path.lastIndexOf("/") + 1);
      const folder = document.createElement("span");
      folder.className = "search-file-folder";
      folder.textContent = file.path.includes("/") ? file.path.slice(0, file.path.lastIndexOf("/")) : "";
      const tally = document.createElement("span");
      tally.className = "search-file-count";
      tally.textContent = String(file.hits.length);
      head.append(svgIcon(ICONS.file), name, folder, tally);
      const list = document.createElement("ul");
      list.className = "search-hits";
      head.addEventListener("click", () => {
        list.hidden = !list.hidden;
        head.setAttribute("aria-expanded", String(!list.hidden));
      });
      for (const hit of file.hits) {
        const index = hits.length;
        const row = document.createElement("li");
        row.className = "search-hit";
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", "false");
        const line = document.createElement("span");
        line.className = "search-line";
        line.textContent = String(hit.line);
        const text = document.createElement("span");
        text.className = "search-text";
        text.append(preview(hit));
        row.append(line, text);
        row.addEventListener("mousedown", (event) => event.preventDefault());
        row.addEventListener("click", () => jump(index));
        list.append(row);
        hits.push({ path: file.path, hit, row });
      }
      group.append(head, list);
      results.append(group);
    }
    if (input.value && total === 0) {
      const empty = document.createElement("p");
      empty.className = "palette-empty";
      empty.textContent = "No results in this project";
      results.append(empty);
    }
  }

  replaceAll.addEventListener("click", () => {
    remembered.replace = replaceInput.value;
    const changed = replaceInFiles(workspace.files(), remembered, replaceInput.value);
    for (const [path, text] of changed) workspace.replaceFile(path, text);
    run();
    count.textContent = `Replaced in ${changed.size} ${changed.size === 1 ? "file" : "files"}`;
  });

  let debounce = 0;
  input.addEventListener("input", () => {
    window.clearTimeout(debounce);
    debounce = window.setTimeout(run, 90);
  });
  replaceInput.addEventListener("input", () => (remembered.replace = replaceInput.value));
  const keys = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive(Math.min(active + 1, hits.length - 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive(Math.max(active - 1, 0));
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (event.currentTarget === replaceInput && event.metaKey) replaceAll.click();
      else jump(active < 0 ? 0 : active);
    }
  };
  input.addEventListener("keydown", keys);
  replaceInput.addEventListener("keydown", keys);

  run();
  input.focus();
  input.select();
}

export function initProjectSearch(workspace: Workspace) {
  registerCommand({
    id: "search.project",
    title: "Search the Project",
    shortcut: "⌘⇧F",
    keys: "mod+shift+f",
    run: () => openProjectSearch(workspace),
  });
}
