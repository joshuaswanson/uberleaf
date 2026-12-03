import type { EditorState } from "@codemirror/state";
import { bibEntries, environmentsIn, labelsIn, macrosIn, type BibEntry, type Label, type Macro } from "./latex";

export interface Workspace {
  /** Text of every editable file, by project path. */
  files: Map<string, string>;
  /** Every file in the project, including images and other binaries. */
  paths: string[];
  root: string;
  current: string;
}

let provide: () => Workspace = () => ({ files: new Map(), paths: [], root: "main.tex", current: "main.tex" });

export function setWorkspace(provider: () => Workspace) {
  provide = provider;
}

/** The workspace with the open file's text taken from the editor, which may be ahead of the saved copy. */
export function workspace(state?: EditorState): Workspace {
  const space = provide();
  if (!state) return space;
  const files = new Map(space.files);
  files.set(space.current, state.doc.toString());
  return { ...space, files };
}

interface Index {
  labels: Label[];
  bib: BibEntry[];
  macros: Macro[];
  environments: string[];
}

const cache = new Map<string, { text: string; index: Index }>();

function indexFile(path: string, text: string): Index {
  const cached = cache.get(path);
  if (cached && cached.text === text) return cached.index;
  const isBib = path.toLowerCase().endsWith(".bib");
  const index: Index = isBib
    ? { labels: [], bib: bibEntries(path, text), macros: [], environments: [] }
    : { labels: labelsIn(path, text), bib: [], macros: macrosIn(text), environments: environmentsIn(text) };
  cache.set(path, { text, index });
  return index;
}

/** Labels, bibliography entries, macros and environments across the whole project. */
export function projectIndex(space: Workspace): Index {
  const all: Index = { labels: [], bib: [], macros: [], environments: [] };
  for (const [path, text] of space.files) {
    const index = indexFile(path, text);
    all.labels.push(...index.labels);
    all.bib.push(...index.bib);
    all.macros.push(...index.macros);
    all.environments.push(...index.environments);
  }
  return all;
}
