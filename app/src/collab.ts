import { invoke } from "@tauri-apps/api/core";
import { Annotation, ChangeSet, EditorState, type Extension, type Transaction } from "@codemirror/state";
import type { EditorView, ViewUpdate } from "@codemirror/view";
import { ProjectSync, diffOp, type Entity, type TreeChange } from "./realtime";
import type { Op } from "./ot";
import { colorFor, cursorExtensions, onLocalPosition, setCarets, showCollaborators } from "./cursors";
import type { FileActions, ProjectFile } from "./files";
import { reviewSavedEdits } from "./review";

/** The parts of an open project that live syncing reads and rewrites. */
export interface SyncedProject {
  id: string;
  root: string;
  files: ProjectFile[];
  texts: Map<string, string>;
  overleaf: Map<string, string>;
  edited: Set<string>;
  states: Map<string, EditorState>;
  current: string;
}

export interface SavedEdit {
  base: string;
  text: string;
}

export interface CollabHost {
  editor: EditorView;
  extensions: unknown[];
  project(): SyncedProject | null;
  savedEdits(projectId: string): Record<string, SavedEdit>;
  storeEdits(projectId: string, edits: Record<string, SavedEdit>): void;
  showFile(path: string): void;
  refreshTree(): void;
  requestTypeset(): void;
  setStatus(text: string, kind?: "" | "busy" | "failed"): void;
  hideNotice(): void;
}

const remote = Annotation.define<boolean>();

let lockedBy: object | null = null;

export const collabExtensions = [
  EditorState.lineSeparator.of("\n"),
  EditorState.transactionFilter.of((tr) => (lockedBy !== null && tr.docChanged && !tr.annotation(remote) ? [] : tr)),
  ...cursorExtensions,
];

function changesFor(length: number, op: Op): ChangeSet {
  let changes = ChangeSet.empty(length);
  for (const c of op) {
    const step =
      "i" in c
        ? ChangeSet.of({ from: c.p, insert: c.i }, changes.newLength)
        : ChangeSet.of({ from: c.p, to: c.p + c.d.length }, changes.newLength);
    changes = changes.compose(step);
  }
  return changes;
}

/** A transaction's edits as one sequential operation. */
function opFor(tr: Transaction): Op {
  const op: Op = [];
  tr.changes.iterChanges((fromA, toA, fromB, _toB, inserted) => {
    if (toA > fromA) op.push({ p: fromB, d: tr.startState.doc.sliceString(fromA, toA) });
    if (inserted.length) op.push({ p: fromB, i: inserted.toString() });
  });
  return op;
}

function renamePaths<T>(map: Map<string, T>, from: string, to: string) {
  for (const [path, value] of [...map]) {
    const moved = movedPath(path, from, to);
    if (moved !== path) {
      map.delete(path);
      map.set(moved, value);
    }
  }
}

function movedPath(path: string, from: string, to: string): string {
  if (path === from) return to;
  if (path.startsWith(`${from}/`)) return to + path.slice(from.length);
  return path;
}

function within(path: string, folder: string): boolean {
  return path === folder || path.startsWith(`${folder}/`);
}

/** Keeps one open Overleaf project in step with everyone else editing it. */
export class Collab {
  readonly sync: ProjectSync;
  private live = false;
  private selectAfterCreate: string | null = null;

  constructor(
    private readonly host: CollabHost,
    private readonly open: SyncedProject,
  ) {
    this.sync = new ProjectSync(open.id, {
      remoteOp: (docId, op) => this.applyRemote(docId, op),
      treeChanged: (change) => void this.treeChanged(change),
      collaboratorsChanged: () => this.showPeople(),
      connectionChanged: (state, detail) => this.connectionChanged(state, detail),
      docSynced: (docId) => this.forgetSavedEdit(this.sync.path(docId)),
    });
  }

  private get current(): boolean {
    return this.host.project() === this.open;
  }

  async start() {
    lockedBy = this;
    this.host.setStatus("Connecting to Overleaf", "busy");
    try {
      const texts = await this.sync.open();
      if (!this.current) return this.sync.close();
      this.reconcile(texts);
      this.live = true;
      this.unlock();
      onLocalPosition((row, column) => {
        const docId = this.sync.idOf(this.open.current, "doc");
        if (docId) this.sync.updatePosition(docId, row, column);
      });
      this.host.refreshTree();
      this.host.requestTypeset();
    } catch (error) {
      this.unlock();
      if (!this.current) return;
      this.host.setStatus(`Working offline: ${String(error).split("\n")[0]}`, "failed");
      this.sync.close();
    }
  }

  /** Shows Overleaf's current text everywhere, and offers any edits saved earlier on this Mac for review. */
  private reconcile(texts: Map<string, string>) {
    const open = this.open;
    const saved = this.host.savedEdits(open.id);
    const toReview: { path: string; mine: string; theirs: string }[] = [];
    for (const [docId, text] of texts) {
      const path = this.sync.path(docId);
      open.overleaf.set(path, text);
      if (saved[path] && saved[path].text !== text) toReview.push({ path, mine: saved[path].text, theirs: text });
      else delete saved[path];
      open.edited.delete(path);
      if (open.texts.get(path) === text) continue;
      open.texts.set(path, text);
      open.states.delete(path);
      if (path === open.current) this.replaceEditorText(text);
      if (path !== open.root) void invoke("update_file", { path, text });
    }
    for (const path of Object.keys(saved)) if (!toReview.some((r) => r.path === path)) delete saved[path];
    this.host.storeEdits(open.id, saved);
    this.host.hideNotice();
    if (toReview.length > 0) {
      reviewSavedEdits(toReview, (path, upload) => {
        if (upload) this.uploadSavedEdit(path);
        const edits = this.host.savedEdits(open.id);
        delete edits[path];
        this.host.storeEdits(open.id, edits);
      });
    }
  }

  private replaceEditorText(text: string) {
    const view = this.host.editor;
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
      annotations: remote.of(true),
    });
  }

  private uploadSavedEdit(path: string) {
    const docId = this.sync.idOf(path, "doc");
    const doc = docId && this.sync.docs.get(docId);
    const saved = this.host.savedEdits(this.open.id)[path];
    if (!doc || !saved) return;
    const op = diffOp(doc.text, saved.text);
    if (path === this.open.current) {
      this.host.editor.dispatch({ changes: changesFor(doc.text.length, op) });
    } else {
      doc.local(op);
      this.open.texts.set(path, doc.text);
      this.open.states.delete(path);
      if (path !== this.open.root) void invoke("update_file", { path, text: doc.text });
      this.host.requestTypeset();
    }
  }

  /** Sends an edit made in the editor; false when it should be kept on this Mac instead. */
  local(path: string, update: ViewUpdate): boolean {
    const typed = update.transactions.filter((tr) => tr.docChanged && !tr.annotation(remote));
    if (typed.length === 0) return true;
    if (!this.live) return false;
    const docId = this.sync.idOf(path, "doc");
    const doc = docId && this.sync.docs.get(docId);
    if (!doc) return false;
    for (const tr of typed) {
      try {
        doc.local(opFor(tr));
      } catch {
        break;
      }
    }
    const text = update.state.doc.toString();
    if (!doc.synced || doc.text !== text) {
      const edits = this.host.savedEdits(this.open.id);
      edits[path] = { base: this.open.overleaf.get(path) ?? "", text };
      this.host.storeEdits(this.open.id, edits);
    }
    if (doc.text !== text) {
      this.host.setStatus("Lost track of an edit; reloading from Overleaf", "failed");
      void this.reload();
    }
    return true;
  }

  /** Sends a whole-file rewrite of a file not shown in the editor; false when it should be kept on this Mac instead. */
  localText(path: string, text: string): boolean {
    if (!this.live) return false;
    const docId = this.sync.idOf(path, "doc");
    const doc = docId && this.sync.docs.get(docId);
    if (!doc) return false;
    const op = diffOp(doc.text, text);
    if (op.length === 0) return true;
    doc.local(op);
    if (!doc.synced) {
      const edits = this.host.savedEdits(this.open.id);
      edits[path] = { base: this.open.overleaf.get(path) ?? "", text };
      this.host.storeEdits(this.open.id, edits);
    }
    return true;
  }

  private async reload() {
    this.close();
    const next = new Collab(this.host, this.open);
    activeCollab = next;
    await next.start();
  }

  private forgetSavedEdit(path: string) {
    const doc = this.sync.docs.get(this.sync.idOf(path, "doc") ?? "");
    if (doc) this.open.overleaf.set(path, doc.text);
    const edits = this.host.savedEdits(this.open.id);
    if (!(path in edits)) return;
    delete edits[path];
    this.host.storeEdits(this.open.id, edits);
  }

  private applyRemote(docId: string, op: Op) {
    if (!this.current) return;
    const path = this.sync.path(docId);
    const open = this.open;
    if (path === open.current) {
      const view = this.host.editor;
      view.dispatch({ changes: changesFor(view.state.doc.length, op), annotations: remote.of(true) });
      return;
    }
    const before = open.texts.get(path) ?? "";
    const state = open.states.get(path);
    if (state) open.states.set(path, state.update({ changes: changesFor(state.doc.length, op), annotations: remote.of(true) }).state);
    const text = this.sync.docs.get(docId)?.text ?? before;
    open.texts.set(path, text);
    if (path !== open.root) void invoke("update_file", { path, text });
    this.host.requestTypeset();
  }

  private showPeople() {
    if (!this.current) return;
    const people = [...this.sync.collaborators.values()];
    showCollaborators(
      people.map((p) => ({
        id: p.clientId,
        name: p.name,
        color: colorFor(p.userId ?? p.clientId),
        file: p.docId ? this.sync.path(p.docId) : undefined,
      })),
    );
    const docId = this.sync.idOf(this.open.current, "doc");
    this.host.editor.dispatch({
      effects: setCarets.of(
        people
          .filter((p) => p.docId === docId && p.row !== undefined)
          .map((p) => ({ id: p.clientId, name: p.name, color: colorFor(p.userId ?? p.clientId), row: p.row!, column: p.column ?? 0 })),
      ),
    });
  }

  /** Called after the editor switches files, so the right collaborators' carets show. */
  fileShown() {
    this.showPeople();
  }

  private connectionChanged(state: "live" | "reconnecting" | "offline", detail?: string) {
    if (!this.current) return;
    if (state === "live") this.host.setStatus("Live on Overleaf");
    else this.host.setStatus(state === "reconnecting" ? "Reconnecting to Overleaf" : `Offline${detail ? `: ${detail}` : ""}`, "busy");
  }

  private async treeChanged(change: TreeChange) {
    if (!this.current) return;
    const open = this.open;
    if (change.kind === "root") {
      open.root = this.sync.path(change.docId);
      this.host.refreshTree();
      this.host.requestTypeset();
      return;
    }
    const { entity } = change;
    if (change.kind === "added") {
      const path = this.sync.path(entity.id);
      if (entity.type === "doc" && !open.files.some((f) => f.path === path)) {
        open.files.push({ path, editable: true });
        const text = await this.sync.addDoc(entity.id);
        open.texts.set(path, text);
        open.overleaf.set(path, text);
        open.states.delete(path);
        if (path === open.current) {
          this.host.editor.setState(EditorState.create({ doc: text, extensions: this.host.extensions as Extension }));
          this.showPeople();
        }
        await invoke("update_file", { path, text });
      } else if (entity.type === "file" && !open.files.some((f) => f.path === path)) {
        open.files.push({ path, editable: false });
        await invoke("fetch_project_file", { projectId: open.id, fileId: entity.id, path }).catch(() => {});
      }
      this.host.refreshTree();
      if (this.selectAfterCreate === path && entity.type === "doc") {
        this.selectAfterCreate = null;
        this.host.showFile(path);
      }
      this.host.requestTypeset();
      return;
    }
    const from = change.oldPath;
    if (change.kind === "removed") {
      open.files = open.files.filter((f) => !within(f.path, from));
      for (const map of [open.texts, open.states, open.overleaf] as Map<string, unknown>[]) {
        for (const path of [...map.keys()]) if (within(path, from)) map.delete(path);
      }
      for (const path of [...open.edited]) if (within(path, from)) open.edited.delete(path);
      if (within(open.current, from) && !within(open.root, from)) this.host.showFile(open.root);
      this.host.refreshTree();
      if (open.texts.has(open.root)) this.host.requestTypeset();
      return;
    }
    const to = this.sync.path(entity.id);
    if (from === to) return;
    open.files = open.files.map((f) => ({ ...f, path: movedPath(f.path, from, to) }));
    renamePaths(open.texts, from, to);
    renamePaths(open.states, from, to);
    renamePaths(open.overleaf, from, to);
    for (const path of [...open.edited]) {
      open.edited.delete(path);
      open.edited.add(movedPath(path, from, to));
    }
    const edits = this.host.savedEdits(open.id);
    for (const path of Object.keys(edits)) {
      const moved = movedPath(path, from, to);
      if (moved !== path) {
        edits[moved] = edits[path];
        delete edits[path];
      }
    }
    this.host.storeEdits(open.id, edits);
    open.root = movedPath(open.root, from, to);
    const wasCurrent = within(open.current, from);
    open.current = movedPath(open.current, from, to);
    for (const e of this.sync.entities.values()) {
      const path = this.sync.path(e.id);
      if (!within(path, to)) continue;
      if (e.type === "doc" && path !== open.root) await invoke("update_file", { path, text: open.texts.get(path) ?? "" });
      if (e.type === "file") await invoke("fetch_project_file", { projectId: open.id, fileId: e.id, path }).catch(() => {});
    }
    if (wasCurrent) document.getElementById("crumb-file")!.textContent = open.current;
    this.host.refreshTree();
    this.host.requestTypeset();
  }

  /** Folders, including empty ones, for the files column. */
  folders(): string[] {
    return [...this.sync.entities.values()].filter((e) => e.type === "folder" && e.parent !== null).map((e) => this.sync.path(e.id));
  }

  private entityAt(path: string): Entity | undefined {
    const id = this.sync.idOf(path);
    return id ? this.sync.entities.get(id) : undefined;
  }

  private async request(method: string, path: string, body?: unknown) {
    return invoke("overleaf_request", { method, path: `/project/${this.open.id}${path}`, body: body ?? null });
  }

  private async attempt(what: string, run: () => Promise<unknown>) {
    try {
      await run();
    } catch (error) {
      this.host.setStatus(`Couldn't ${what}: ${error}`, "failed");
    }
  }

  readonly actions: FileActions = {
    canEdit: () => this.live && this.sync.permissions !== "readOnly",
    createDoc: (folder, name) =>
      this.attempt(`create ${name}`, async () => {
        this.selectAfterCreate = folder ? `${folder}/${name}` : name;
        await this.request("POST", "/doc", { parent_folder_id: this.sync.idOf(folder, "folder"), name });
      }),
    createFolder: (folder, name) =>
      this.attempt(`create ${name}`, () =>
        this.request("POST", "/folder", { parent_folder_id: this.sync.idOf(folder, "folder"), name }),
      ),
    rename: (path, name) =>
      this.attempt(`rename ${path}`, async () => {
        const entity = this.entityAt(path);
        if (entity) await this.request("POST", `/${entity.type}/${entity.id}/rename`, { name });
      }),
    remove: (path) =>
      this.attempt(`delete ${path}`, async () => {
        const entity = this.entityAt(path);
        if (entity) await this.request("DELETE", `/${entity.type}/${entity.id}`);
      }),
    upload: (folder, files) =>
      this.attempt("upload", async () => {
        const folderId = this.sync.idOf(folder, "folder")!;
        for (const file of files) {
          this.host.setStatus(`Uploading ${file.name}`, "busy");
          const data = Array.from(new Uint8Array(await file.arrayBuffer()));
          await invoke("overleaf_upload", { projectId: this.open.id, folderId, name: file.name, data });
        }
        this.host.setStatus("Live on Overleaf");
      }),
  };

  private unlock() {
    if (lockedBy === this) lockedBy = null;
  }

  close() {
    this.live = false;
    this.unlock();
    onLocalPosition(null);
    showCollaborators([]);
    this.sync.close();
  }
}

let activeCollab: Collab | null = null;

export function collab(): Collab | null {
  return activeCollab;
}

/** Starts live syncing for a freshly opened project, ending any earlier connection. */
export function startCollab(host: CollabHost, open: SyncedProject | null) {
  activeCollab?.close();
  activeCollab = open ? new Collab(host, open) : null;
  void activeCollab?.start();
}
