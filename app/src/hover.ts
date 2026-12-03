import { hoverTooltip, type Tooltip } from "@codemirror/view";
import { projectIndex, workspace } from "./projectindex";

const ARGUMENT = /\\([a-zA-Z]*cite[a-zA-Z]*|nocite|ref|eqref|cref|Cref|autoref|pageref|nameref|vref|labelcref)\*?(?:\[[^\]]*\])*\{([^}]*)\}/g;

function card(className: string, ...parts: (HTMLElement | string | null)[]): HTMLElement {
  const box = document.createElement("div");
  box.className = `cm-latex-card ${className}`;
  for (const part of parts) if (part) box.append(part);
  return box;
}

function element(tag: string, className: string, text: string): HTMLElement {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

function authors(list: string | undefined): string {
  if (!list) return "";
  const names = list.split(/\s+and\s+/).map((name) => {
    const [last, first] = name.includes(",") ? name.split(",").map((p) => p.trim()) : [name.split(" ").pop()!, ""];
    return first ? `${first} ${last}` : last;
  });
  return names.length > 3 ? `${names.slice(0, 3).join(", ")} et al.` : names.join(", ");
}

/** A card describing the citation key or label under the pointer. */
export const latexHover = hoverTooltip((view, pos): Tooltip | null => {
  const line = view.state.doc.lineAt(pos);
  for (const match of line.text.matchAll(ARGUMENT)) {
    const open = line.from + match.index! + match[0].length - match[2].length - 1;
    if (pos <= open || pos > open + match[2].length) continue;
    let start = open + 1;
    for (const raw of match[2].split(",")) {
      const end = start + raw.length;
      if (pos >= start && pos <= end) {
        const key = raw.trim();
        const index = projectIndex(workspace(view.state));
        const isCite = /cite/.test(match[1]);
        const create = () => {
          if (isCite) {
            const entry = index.bib.find((e) => e.key === key);
            if (!entry) return { dom: card("is-missing", element("div", "cm-card-title", `No entry “${key}” in the project's .bib files`)) };
            const f = entry.fields;
            const venue = f.journal ?? f.booktitle ?? f.publisher ?? f.howpublished ?? "";
            return {
              dom: card(
                "is-cite",
                element("div", "cm-card-title", f.title ?? key),
                f.author ? element("div", "cm-card-line", authors(f.author)) : null,
                element("div", "cm-card-meta", [venue, f.year].filter(Boolean).join(", ") || entry.type),
              ),
            };
          }
          const label = index.labels.find((l) => l.key === key);
          if (!label) return { dom: card("is-missing", element("div", "cm-card-title", `No \\label{${key}} in the project`)) };
          return {
            dom: card(
              "is-ref",
              element("div", "cm-card-kind", label.kind),
              label.context ? element("div", label.kind.startsWith("equation") || label.kind.startsWith("align") ? "cm-card-math" : "cm-card-title", label.context) : null,
              element("div", "cm-card-meta", label.path),
            ),
          };
        };
        return { pos: start + raw.indexOf(key), end: start + raw.indexOf(key) + key.length, above: true, create };
      }
      start = end + 1;
    }
  }
  return null;
});
