import { StateEffect, StateField, type EditorState } from "@codemirror/state";
import { Decoration, EditorView, WidgetType, type DecorationSet } from "@codemirror/view";

export interface Caret {
  id: string;
  name: string;
  color: string;
  row: number;
  column: number;
}

const PALETTE = ["#c2410c", "#7c3aed", "#0f766e", "#be185d", "#4d7c0f", "#a16207", "#1d4ed8", "#9f1239"];

export function colorFor(userId: string): string {
  let hash = 0;
  for (const c of userId) hash = (hash * 31 + c.charCodeAt(0)) >>> 0;
  return PALETTE[hash % PALETTE.length];
}

export function initials(name: string): string {
  const words = name.split(/[\s@.]+/).filter(Boolean);
  return ((words[0]?.[0] ?? "?") + (words.length > 1 ? words[words.length - 1][0] : "")).toUpperCase();
}

class CaretWidget extends WidgetType {
  constructor(
    readonly name: string,
    readonly color: string,
  ) {
    super();
  }

  eq(other: CaretWidget) {
    return other.name === this.name && other.color === this.color;
  }

  toDOM() {
    const caret = document.createElement("span");
    caret.className = "cm-remote-caret";
    caret.style.setProperty("--caret", this.color);
    const label = document.createElement("span");
    label.className = "cm-remote-name";
    label.textContent = this.name;
    caret.append(label);
    return caret;
  }

  ignoreEvent() {
    return true;
  }
}

export const setCarets = StateEffect.define<Caret[]>();

function offset(state: EditorState, row: number, column: number): number {
  const line = state.doc.line(Math.min(Math.max(row + 1, 1), state.doc.lines));
  return line.from + Math.min(Math.max(column, 0), line.length);
}

const caretField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(carets, transaction) {
    carets = carets.map(transaction.changes);
    for (const effect of transaction.effects) {
      if (!effect.is(setCarets)) continue;
      const ranges = effect.value
        .map((c) => ({ c, at: offset(transaction.state, c.row, c.column) }))
        .sort((a, b) => a.at - b.at)
        .map(({ c, at }) => Decoration.widget({ widget: new CaretWidget(c.name, c.color), side: 1 }).range(at));
      carets = Decoration.set(ranges);
    }
    return carets;
  },
  provide: (field) => EditorView.decorations.from(field),
});

let positionListener: ((row: number, column: number) => void) | null = null;
let positionTimer = 0;

/** Receives the local caret position, at most twice a second, as Overleaf's zero-based row and column. */
export function onLocalPosition(listener: ((row: number, column: number) => void) | null) {
  positionListener = listener;
}

export const cursorExtensions = [
  caretField,
  EditorView.updateListener.of((update) => {
    if (!positionListener || !(update.selectionSet || update.docChanged || update.focusChanged)) return;
    const head = update.state.selection.main.head;
    const line = update.state.doc.lineAt(head);
    window.clearTimeout(positionTimer);
    positionTimer = window.setTimeout(() => positionListener?.(line.number - 1, head - line.from), 500);
  }),
];

const strip = document.getElementById("collaborators");

export function showCollaborators(people: { id: string; name: string; color: string; file?: string }[]) {
  if (!strip) return;
  strip.replaceChildren(
    ...people.map((p) => {
      const badge = document.createElement("span");
      badge.className = "collaborator";
      badge.style.setProperty("--caret", p.color);
      badge.textContent = initials(p.name);
      badge.title = p.file ? `${p.name} · ${p.file}` : p.name;
      return badge;
    }),
  );
  strip.hidden = people.length === 0;
}
