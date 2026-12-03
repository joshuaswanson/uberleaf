import { commands, registerCommand } from "./commands";
import { rank } from "./fuzzy";
import { parseOutline } from "./outline";
import { ICONS, highlighted, openOverlay, svgIcon } from "./overlay";
import type { Workspace } from "./workspace";

export interface PaletteItem {
  title: string;
  detail?: string;
  hint?: string;
  icon: keyof typeof ICONS;
  group?: string;
  positions?: number[];
  run(): void;
}

interface PaletteOptions {
  placeholder: string;
  initial?: string;
  items(query: string): PaletteItem[];
  empty(query: string): string;
}

/** A searchable list in a floating panel, driven entirely from the keyboard or the mouse. */
export function openPalette(options: PaletteOptions) {
  const overlay = openOverlay("palette");
  const field = document.createElement("label");
  field.className = "overlay-field";
  const input = document.createElement("input");
  input.className = "overlay-input";
  input.placeholder = options.placeholder;
  input.setAttribute("aria-label", options.placeholder);
  input.spellcheck = false;
  input.autocomplete = "off";
  input.value = options.initial ?? "";
  field.append(svgIcon(ICONS.search, "overlay-field-icon"), input);

  const list = document.createElement("ul");
  list.className = "palette-list";
  list.setAttribute("role", "listbox");
  list.id = "palette-list";
  input.setAttribute("role", "combobox");
  input.setAttribute("aria-controls", list.id);
  input.setAttribute("aria-expanded", "true");
  overlay.panel.append(field, list);

  let items: PaletteItem[] = [];
  let active = 0;
  let rows: HTMLElement[] = [];

  const setActive = (index: number, scroll: boolean) => {
    rows[active]?.setAttribute("aria-selected", "false");
    active = Math.max(0, Math.min(index, items.length - 1));
    const row = rows[active];
    if (!row) return;
    row.setAttribute("aria-selected", "true");
    input.setAttribute("aria-activedescendant", row.id);
    if (scroll) row.scrollIntoView({ block: "nearest" });
  };

  const choose = (index: number) => {
    const item = items[index];
    if (!item) return;
    overlay.close();
    item.run();
  };

  const render = () => {
    items = options.items(input.value);
    rows = [];
    list.replaceChildren();
    if (items.length === 0) {
      const empty = document.createElement("li");
      empty.className = "palette-empty";
      empty.textContent = options.empty(input.value);
      list.append(empty);
      return;
    }
    let group: string | undefined;
    items.forEach((item, index) => {
      if (item.group && item.group !== group) {
        group = item.group;
        const heading = document.createElement("li");
        heading.className = "palette-group";
        heading.setAttribute("role", "presentation");
        heading.textContent = group;
        list.append(heading);
      }
      const row = document.createElement("li");
      row.className = "palette-row";
      row.id = `palette-item-${index}`;
      row.setAttribute("role", "option");
      row.setAttribute("aria-selected", "false");
      const title = document.createElement("span");
      title.className = "palette-title";
      title.append(highlighted(item.title, item.positions ?? []));
      const text = document.createElement("span");
      text.className = "palette-text";
      text.append(title);
      if (item.detail) {
        const detail = document.createElement("span");
        detail.className = "palette-detail";
        detail.textContent = item.detail;
        text.append(detail);
      }
      row.append(svgIcon(ICONS[item.icon]), text);
      if (item.hint) {
        const hint = document.createElement("kbd");
        hint.className = "palette-hint";
        hint.textContent = item.hint;
        row.append(hint);
      }
      row.addEventListener("mousemove", () => {
        if (active !== index) setActive(index, false);
      });
      row.addEventListener("mousedown", (event) => event.preventDefault());
      row.addEventListener("click", () => choose(index));
      rows.push(row);
      list.append(row);
    });
    setActive(0, true);
  };

  input.addEventListener("input", render);
  input.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown" || (event.ctrlKey && event.key === "n")) {
      event.preventDefault();
      setActive((active + 1) % Math.max(items.length, 1), true);
    } else if (event.key === "ArrowUp" || (event.ctrlKey && event.key === "p")) {
      event.preventDefault();
      setActive((active - 1 + items.length) % Math.max(items.length, 1), true);
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(active);
    }
  });
  render();
  input.focus();
  input.select();
}

function commandItems(query: string): PaletteItem[] {
  return rank(query, commands(), (command) => command.title).map(({ item, match }) => ({
    title: item.title,
    hint: item.shortcut,
    icon: "command" as const,
    positions: match.positions,
    run: item.run,
  }));
}

export function openCommandPalette() {
  openPalette({
    placeholder: "Run a command",
    items: commandItems,
    empty: () => "No matching command",
  });
}

function folderOf(path: string): string | undefined {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? undefined : path.slice(0, slash);
}

function lineOf(text: string, offset: number): number {
  let line = 1;
  for (let i = 0; i < offset; i++) if (text.charCodeAt(i) === 10) line++;
  return line;
}

/** Files, sections, figures and labels of the open document; a leading ">" switches to commands. */
export function openQuickOpen(workspace: Workspace) {
  const files = workspace.files();
  const outline = parseOutline(files, workspace.root());
  type Target = { title: string; detail?: string; icon: PaletteItem["icon"]; group: string; run(): void };
  const targets: Target[] = [];
  if (workspace.isProject()) {
    for (const path of [...files.keys()].sort((a, b) => a.localeCompare(b))) {
      const name = path.slice(path.lastIndexOf("/") + 1);
      targets.push({ title: name, detail: folderOf(path), icon: "file", group: "Files", run: () => workspace.reveal(path, 0) });
    }
  }
  for (const entry of outline.entries) {
    const where = `${entry.path}:${lineOf(files.get(entry.path)!, entry.from)}`;
    const icon = entry.kind === "figure" ? "figure" : entry.kind === "table" ? "table" : "section";
    targets.push({ title: entry.title || "(untitled)", detail: where, icon, group: "Outline", run: () => workspace.reveal(entry.path, entry.from) });
  }
  for (const label of outline.labels) {
    targets.push({ title: label.key, detail: label.path, icon: "label", group: "Labels", run: () => workspace.reveal(label.path, label.from) });
  }
  openPalette({
    placeholder: "Go to a file, section or label  (type > for commands)",
    items: (query) => {
      if (query.startsWith(">")) return commandItems(query.slice(1));
      const ranked = rank(query, targets, (target) => target.title, query.trim() ? 60 : 200);
      return ranked.map(({ item, match }) => ({ ...item, group: query.trim() ? undefined : item.group, positions: match.positions }));
    },
    empty: (query) => (query.startsWith(">") ? "No matching command" : "Nothing matches"),
  });
}

export function initPalettes(workspace: Workspace) {
  registerCommand({ id: "palette.commands", title: "Show All Commands", shortcut: "⌘K", keys: "mod+k", run: openCommandPalette });
  registerCommand({ id: "palette.commands-alt", title: "Show All Commands", keys: "mod+shift+p", hidden: true, run: openCommandPalette });
  registerCommand({ id: "palette.quick-open", title: "Go to File, Section or Label", shortcut: "⌘P", keys: "mod+p", run: () => openQuickOpen(workspace) });
}
