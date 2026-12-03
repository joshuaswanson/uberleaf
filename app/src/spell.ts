import { RangeSetBuilder } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, hoverTooltip, type DecorationSet, type ViewUpdate } from "@codemirror/view";
import { proseWords } from "./latex";

interface Speller {
  correct(word: string): boolean;
  suggest(word: string): string[];
  add(word: string): void;
}

const PERSONAL_KEY = "uberleaf:dictionary";

function personalWords(): string[] {
  return JSON.parse(localStorage.getItem(PERSONAL_KEY) ?? "[]");
}

let speller: Speller | null = null;
let loading: Promise<Speller> | null = null;
const verdicts = new Map<string, boolean>();
const listeners = new Set<() => void>();

function load(): Promise<Speller> {
  loading ??= Promise.all([
    import("nspell"),
    import("../node_modules/dictionary-en/index.aff?raw"),
    import("../node_modules/dictionary-en/index.dic?raw"),
  ]).then(([nspell, aff, dic]) => {
    const checker = nspell.default({ aff: aff.default, dic: dic.default }) as Speller;
    for (const word of personalWords()) checker.add(word);
    speller = checker;
    for (const notify of listeners) notify();
    return checker;
  });
  return loading;
}

function skip(word: string): boolean {
  return word.length < 2 || /\d/.test(word) || /^\p{Lu}+$/u.test(word) || /\p{Ll}\p{Lu}/u.test(word);
}

function correct(word: string): boolean {
  if (!speller || skip(word)) return true;
  const known = verdicts.get(word);
  if (known !== undefined) return known;
  const verdict = speller.correct(word) || speller.correct(word.replace(/’/g, "'"));
  verdicts.set(word, verdict);
  return verdict;
}

export function addToDictionary(word: string) {
  const words = new Set(personalWords());
  words.add(word);
  localStorage.setItem(PERSONAL_KEY, JSON.stringify([...words]));
  speller?.add(word);
  verdicts.set(word, true);
  for (const notify of listeners) notify();
}

const misspelled = Decoration.mark({ class: "cm-misspelled" });

function decorations(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  if (!speller) return builder.finish();
  const text = view.state.doc.toString();
  const words = proseWords(text);
  for (const { from, to } of view.visibleRanges) {
    for (const word of words) {
      if (word.to <= from || word.from >= to) continue;
      if (!correct(word.word)) builder.add(word.from, word.to, misspelled);
    }
  }
  return builder.finish();
}

const spellPlugin = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet = Decoration.none;
    timer = 0;
    refresh: () => void;

    constructor(readonly view: EditorView) {
      this.refresh = () => {
        this.decorations = decorations(this.view);
        this.view.dispatch({});
      };
      listeners.add(this.refresh);
      if (speller) this.decorations = decorations(view);
      else window.setTimeout(() => void load(), 1500);
    }

    update(update: ViewUpdate) {
      if (update.docChanged) this.decorations = this.decorations.map(update.changes);
      if (update.docChanged || update.viewportChanged) {
        window.clearTimeout(this.timer);
        this.timer = window.setTimeout(this.refresh, update.docChanged ? 350 : 60);
      }
    }

    destroy() {
      listeners.delete(this.refresh);
      window.clearTimeout(this.timer);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

function misspelledAt(view: EditorView, pos: number): { from: number; to: number; word: string } | null {
  const plugin = view.plugin(spellPlugin);
  if (!plugin) return null;
  let found: { from: number; to: number } | null = null;
  plugin.decorations.between(pos, pos, (from, to) => {
    found = { from, to };
  });
  if (!found) return null;
  const { from, to } = found;
  return { from, to, word: view.state.sliceDoc(from, to) };
}

function suggestionsMenu(view: EditorView, spot: { from: number; to: number; word: string }, done: () => void): HTMLElement {
  const box = document.createElement("div");
  box.className = "cm-spell-menu";
  const suggestions = speller?.suggest(spot.word).slice(0, 5) ?? [];
  if (suggestions.length === 0) {
    const none = document.createElement("div");
    none.className = "cm-spell-none";
    none.textContent = "No suggestions";
    box.append(none);
  }
  for (const suggestion of suggestions) {
    const button = document.createElement("button");
    button.className = "cm-spell-suggestion";
    button.textContent = suggestion;
    button.addEventListener("mousedown", (event) => event.preventDefault());
    button.addEventListener("click", () => {
      view.dispatch({ changes: { from: spot.from, to: spot.to, insert: suggestion } });
      done();
      view.focus();
    });
    box.append(button);
  }
  const add = document.createElement("button");
  add.className = "cm-spell-add";
  add.textContent = `Add “${spot.word}” to dictionary`;
  add.addEventListener("mousedown", (event) => event.preventDefault());
  add.addEventListener("click", () => {
    addToDictionary(spot.word);
    done();
  });
  box.append(add);
  return box;
}

const spellHover = hoverTooltip((view, pos) => {
  const spot = misspelledAt(view, pos);
  if (!spot) return null;
  return {
    pos: spot.from,
    end: spot.to,
    above: false,
    create: () => ({ dom: suggestionsMenu(view, spot, () => view.dispatch({})) }),
  };
}, { hoverTime: 450 });

let openMenu: HTMLElement | null = null;

function dismiss(event: Event) {
  if (event instanceof KeyboardEvent ? event.key === "Escape" : !openMenu?.contains(event.target as Node)) closeMenu();
}

function closeMenu() {
  openMenu?.remove();
  openMenu = null;
  document.removeEventListener("mousedown", dismiss, true);
  document.removeEventListener("keydown", dismiss, true);
}

const spellContextMenu = EditorView.domEventHandlers({
  contextmenu(event, view) {
    const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
    const spot = pos === null ? null : misspelledAt(view, pos);
    if (!spot) return false;
    event.preventDefault();
    closeMenu();
    const menu = suggestionsMenu(view, spot, closeMenu);
    menu.classList.add("is-floating");
    menu.style.left = `${event.clientX}px`;
    menu.style.top = `${event.clientY + 4}px`;
    document.body.append(menu);
    openMenu = menu;
    document.addEventListener("mousedown", dismiss, true);
    document.addEventListener("keydown", dismiss, true);
    return true;
  },
});

export const spellCheck = [spellPlugin, spellHover, spellContextMenu];
