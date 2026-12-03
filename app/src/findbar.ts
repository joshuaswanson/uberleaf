import type { EditorState } from "@codemirror/state";
import { EditorView, type Panel, type ViewUpdate } from "@codemirror/view";
import {
  SearchQuery,
  closeSearchPanel,
  findNext,
  findPrevious,
  getSearchQuery,
  replaceAll,
  replaceNext,
  search,
  setSearchQuery,
} from "@codemirror/search";

const MATCH_LIMIT = 9999;

const GLYPHS = {
  search: '<circle cx="7" cy="7" r="4.2" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="m10.2 10.2 3.3 3.3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>',
  up: '<path d="M4.5 10 8 6.5l3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>',
  down: '<path d="M4.5 6.5 8 10l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>',
  close: '<path d="m4.5 4.5 7 7m0-7-7 7" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>',
  replace: '<path d="M3 5.5h8.5L9.5 3.5M13 10.5H4.5l2 2" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>',
};

function glyph(name: keyof typeof GLYPHS): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  svg.innerHTML = GLYPHS[name];
  return svg;
}

function iconButton(name: keyof typeof GLYPHS, label: string, run: () => void): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "find-icon";
  button.setAttribute("aria-label", label);
  button.title = label;
  button.append(glyph(name));
  button.addEventListener("mousedown", (event) => event.preventDefault());
  button.addEventListener("click", run);
  return button;
}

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

/** How many matches there are and which one the selection sits on. */
function tally(state: EditorState, query: SearchQuery): { total: number; current: number } {
  if (!query.valid) return { total: 0, current: 0 };
  const cursor = query.getCursor(state);
  const selection = state.selection.main;
  let total = 0;
  let current = 0;
  for (let next = cursor.next(); !next.done && total < MATCH_LIMIT; next = cursor.next()) {
    total++;
    if (next.value.from === selection.from && next.value.to === selection.to) current = total;
  }
  return { total, current };
}

function createPanel(view: EditorView): Panel {
  const initial = getSearchQuery(view.state);
  let options = {
    caseSensitive: initial.caseSensitive,
    wholeWord: initial.wholeWord,
    regexp: initial.regexp,
  };

  const dom = document.createElement("div");
  dom.className = "find-bar";
  dom.setAttribute("role", "search");

  const findRow = document.createElement("div");
  findRow.className = "find-row";
  const field = document.createElement("label");
  field.className = "find-field";
  const input = document.createElement("input");
  input.className = "find-input";
  input.placeholder = "Find";
  input.setAttribute("aria-label", "Find");
  input.setAttribute("main-field", "true");
  input.spellcheck = false;
  input.value = initial.search;
  const count = document.createElement("span");
  count.className = "find-count";
  count.setAttribute("aria-live", "polite");
  field.append(glyph("search"), input, count);

  const replaceRow = document.createElement("div");
  replaceRow.className = "find-row find-replace-row";
  replaceRow.hidden = !initial.replace;
  const replaceField = document.createElement("label");
  replaceField.className = "find-field";
  const replaceInput = document.createElement("input");
  replaceInput.className = "find-input";
  replaceInput.placeholder = "Replace";
  replaceInput.setAttribute("aria-label", "Replace with");
  replaceInput.spellcheck = false;
  replaceInput.value = initial.replace;
  replaceField.append(glyph("replace"), replaceInput);
  const replaceOne = document.createElement("button");
  replaceOne.type = "button";
  replaceOne.className = "find-action";
  replaceOne.textContent = "Replace";
  replaceOne.addEventListener("click", () => replaceNext(view));
  const replaceEvery = document.createElement("button");
  replaceEvery.type = "button";
  replaceEvery.className = "find-action";
  replaceEvery.textContent = "All";
  replaceEvery.title = "Replace all";
  replaceEvery.addEventListener("click", () => replaceAll(view));
  replaceRow.append(replaceField, replaceOne, replaceEvery);

  const commit = () => {
    const query = new SearchQuery({ search: input.value, replace: replaceInput.value, ...options });
    if (!query.eq(getSearchQuery(view.state))) view.dispatch({ effects: setSearchQuery.of(query) });
  };

  const showReplace = iconButton("replace", "Show replace", () => {
    replaceRow.hidden = !replaceRow.hidden;
    showReplace.setAttribute("aria-pressed", String(!replaceRow.hidden));
    (replaceRow.hidden ? input : replaceInput).focus();
  });
  showReplace.setAttribute("aria-pressed", String(!replaceRow.hidden));

  findRow.append(
    field,
    toggle("Aa", "Match case", options.caseSensitive, (on) => ((options = { ...options, caseSensitive: on }), commit())),
    toggle("W", "Whole word", options.wholeWord, (on) => ((options = { ...options, wholeWord: on }), commit())),
    toggle(".*", "Regular expression", options.regexp, (on) => ((options = { ...options, regexp: on }), commit())),
    iconButton("up", "Previous match", () => findPrevious(view)),
    iconButton("down", "Next match", () => findNext(view)),
    showReplace,
    iconButton("close", "Close", () => closeSearchPanel(view)),
  );
  dom.append(findRow, replaceRow);

  input.addEventListener("input", () => {
    commit();
    findNext(view);
    input.focus();
  });
  replaceInput.addEventListener("input", commit);
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      (event.shiftKey ? findPrevious : findNext)(view);
    } else if (event.key === "Escape") {
      event.preventDefault();
      closeSearchPanel(view);
      view.focus();
    }
  });
  replaceInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      (event.metaKey ? replaceAll : replaceNext)(view);
    } else if (event.key === "Escape") {
      event.preventDefault();
      closeSearchPanel(view);
      view.focus();
    }
  });

  const refresh = (state: EditorState) => {
    const query = getSearchQuery(state);
    if (!query.search) {
      count.textContent = "";
      field.classList.remove("no-match");
      return;
    }
    const { total, current } = tally(state, query);
    const more = total >= MATCH_LIMIT ? "+" : "";
    count.textContent = total === 0 ? "No results" : current ? `${current} of ${total}${more}` : `${total}${more}`;
    field.classList.toggle("no-match", total === 0);
  };

  return {
    dom,
    top: true,
    mount() {
      input.select();
      refresh(view.state);
    },
    update(update: ViewUpdate) {
      if (update.docChanged || update.selectionSet || update.transactions.some((t) => t.effects.some((e) => e.is(setSearchQuery)))) {
        const query = getSearchQuery(update.state);
        if (query.search !== input.value) input.value = query.search;
        refresh(update.state);
      }
    },
  };
}

export const findBar = [search({ top: true, createPanel })];
