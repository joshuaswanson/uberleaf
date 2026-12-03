import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { apply, compose, transformX, type Op } from "./ot";

export type EntityType = "doc" | "file" | "folder";

export interface Entity {
  id: string;
  name: string;
  type: EntityType;
  parent: string | null;
}

export interface Collaborator {
  clientId: string;
  userId: string;
  name: string;
  email: string;
  docId?: string;
  row?: number;
  column?: number;
}

interface Update {
  doc: string;
  v: number;
  op?: Op;
  meta?: { source?: string; user_id?: string };
}

export interface SyncHandlers {
  /** A collaborator's edit, already transformed to apply to the text as it stands here. */
  remoteOp(docId: string, op: Op): void;
  treeChanged(change: TreeChange): void;
  collaboratorsChanged(): void;
  connectionChanged(state: "live" | "reconnecting" | "offline", detail?: string): void;
  /** Everything typed in a document has reached Overleaf. */
  docSynced(docId: string): void;
}

export type TreeChange =
  | { kind: "added"; entity: Entity }
  | { kind: "renamed" | "moved"; entity: Entity; oldPath: string }
  | { kind: "removed"; entity: Entity; oldPath: string }
  | { kind: "root"; docId: string };

const RESEND_AFTER = 5000;

/** Overleaf sends document lines as UTF-8 bytes packed into one character each. */
export function decodeLines(lines: string[]): string {
  const packed = lines.join("\n");
  if (/[^\u0000-ÿ]/.test(packed)) return packed;
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(packed, (c) => c.charCodeAt(0)));
  } catch {
    return packed;
  }
}

/** The single replace that turns one text into another, as an operation. */
export function diffOp(from: string, to: string): Op {
  let start = 0;
  while (start < from.length && start < to.length && from[start] === to[start]) start++;
  let end = 0;
  while (end < from.length - start && end < to.length - start && from[from.length - 1 - end] === to[to.length - 1 - end]) end++;
  const op: Op = [];
  const removed = from.slice(start, from.length - end);
  const added = to.slice(start, to.length - end);
  if (removed) op.push({ p: start, d: removed });
  if (added) op.push({ p: start, i: added });
  return op;
}

/** One document's OT client state: at most one operation in flight, the rest buffered. */
export class DocSync {
  inflight: Op | null = null;
  pending: Op | null = null;
  private sentBy: string[] = [];
  private resendTimer = 0;

  constructor(
    readonly docId: string,
    public text: string,
    public version: number,
    private readonly project: ProjectSync,
  ) {}

  local(op: Op) {
    if (op.length === 0) return;
    this.text = apply(this.text, op);
    this.pending = this.pending ? compose(this.pending, op) : op;
    this.flush();
  }

  get synced(): boolean {
    return !this.inflight && !this.pending;
  }

  flush() {
    if (this.inflight || !this.pending || !this.project.live) return;
    this.inflight = this.pending;
    this.pending = null;
    this.sentBy = [];
    this.send();
  }

  private send() {
    if (!this.inflight || !this.project.live) return;
    const publicId = this.project.publicId;
    const update: Record<string, unknown> = { doc: this.docId, op: this.inflight, v: this.version };
    if (this.sentBy.length > 0) update.dupIfSource = [...this.sentBy];
    if (!this.sentBy.includes(publicId)) this.sentBy.push(publicId);
    window.clearTimeout(this.resendTimer);
    this.resendTimer = window.setTimeout(() => this.send(), RESEND_AFTER);
    this.project.emit("applyOtUpdate", [this.docId, update], true).then(
      (reply) => reply[0] && this.project.reportError(reply[0]),
      () => {},
    );
  }

  acknowledged(v: number) {
    if (!this.inflight) return;
    window.clearTimeout(this.resendTimer);
    this.inflight = null;
    this.version = v + 1;
    this.flush();
    if (this.synced) this.project.handlers.docSynced(this.docId);
  }

  remote(update: Update): "applied" | "stale" | "gap" {
    if (update.v < this.version) return "stale";
    if (update.v > this.version) return "gap";
    if (this.inflight && update.meta?.source && this.sentBy.includes(update.meta.source)) {
      this.acknowledged(update.v);
      return "applied";
    }
    let op = update.op ?? [];
    if (this.inflight) [this.inflight, op] = transformX(this.inflight, op);
    if (this.pending) [this.pending, op] = transformX(this.pending, op);
    this.version++;
    this.text = apply(this.text, op);
    this.project.handlers.remoteOp(this.docId, op);
    return "applied";
  }

  /** After reconnecting: replay what was missed, then send what is still unacknowledged. */
  resume(missed: Update[]) {
    for (const update of missed) this.remote(update);
    if (this.inflight) this.send();
    else this.flush();
  }

  stop() {
    window.clearTimeout(this.resendTimer);
  }
}

/** A live connection to one Overleaf project. */
export class ProjectSync {
  publicId = "";
  live = false;
  permissions = "";
  rootDocId = "";
  rootFolderId = "";
  readonly entities = new Map<string, Entity>();
  readonly docs = new Map<string, DocSync>();
  readonly collaborators = new Map<string, Collaborator>();
  private generation = 0;
  private unlisten: UnlistenFn[] = [];
  private closed = false;
  private retry = 0;

  constructor(
    readonly projectId: string,
    readonly handlers: SyncHandlers,
  ) {}

  path(id: string): string {
    const parts: string[] = [];
    for (let e = this.entities.get(id); e && e.parent !== null; e = this.entities.get(e.parent)) parts.unshift(e.name);
    return parts.join("/");
  }

  idOf(path: string, type?: EntityType): string | undefined {
    for (const e of this.entities.values()) {
      if ((!type || e.type === type) && e.parent !== null && this.path(e.id) === path) return e.id;
    }
    if (path === "" && (!type || type === "folder")) return this.rootFolderId;
    return undefined;
  }

  emit(name: string, args: unknown[], ack = false): Promise<unknown[]> {
    return invoke<unknown[]>("realtime_emit", { name, args, ack });
  }

  reportError(error: unknown) {
    this.handlers.connectionChanged("reconnecting", typeof error === "object" ? JSON.stringify(error) : String(error));
  }

  private readTree(folder: any, parent: string | null) {
    this.entities.set(folder._id, { id: folder._id, name: folder.name, type: "folder", parent });
    for (const doc of folder.docs ?? []) this.entities.set(doc._id, { id: doc._id, name: doc.name, type: "doc", parent: folder._id });
    for (const file of folder.fileRefs ?? []) this.entities.set(file._id, { id: file._id, name: file.name, type: "file", parent: folder._id });
    for (const child of folder.folders ?? []) this.readTree(child, folder._id);
  }

  private async join(): Promise<void> {
    const joined = await invoke<{ generation: number; response: any }>("realtime_connect", { projectId: this.projectId });
    this.generation = joined.generation;
    const { publicId, project, permissionsLevel } = joined.response;
    this.publicId = publicId;
    this.permissions = permissionsLevel;
    this.rootDocId = project.rootDoc_id ?? "";
    this.entities.clear();
    this.rootFolderId = project.rootFolder[0]._id;
    this.readTree(project.rootFolder[0], null);
    this.live = true;
    this.retry = 0;
  }

  /** Joins a document; with a known version, also returns the updates made since. */
  async joinDoc(docId: string, fromVersion?: number): Promise<{ text: string; version: number; missed: Update[] }> {
    const args: unknown[] = fromVersion === undefined ? [docId, { encodeRanges: true }] : [docId, fromVersion, { encodeRanges: true }];
    const [error, lines, version, missed] = (await this.emit("joinDoc", args, true)) as [unknown, string[], number, Update[]];
    if (error) throw new Error(typeof error === "object" ? JSON.stringify(error) : String(error));
    return { text: decodeLines(lines), version, missed: missed ?? [] };
  }

  /** Connects and joins every editable document, returning each one's current text. */
  async open(): Promise<Map<string, string>> {
    await this.listen();
    await this.join();
    const texts = new Map<string, string>();
    for (const entity of this.entities.values()) {
      if (entity.type !== "doc") continue;
      const { text, version } = await this.joinDoc(entity.id);
      this.docs.set(entity.id, new DocSync(entity.id, text, version, this));
      texts.set(entity.id, text);
    }
    void this.refreshCollaborators();
    this.handlers.connectionChanged("live");
    return texts;
  }

  private async listen() {
    this.unlisten.push(
      await listen<{ generation: number; name: string; args: any[] }>("realtime", (event) => {
        if (event.payload.generation === this.generation) this.handle(event.payload.name, event.payload.args);
      }),
      await listen<{ generation: number; reason: string }>("realtime-closed", (event) => {
        if (event.payload.generation === this.generation) void this.lost(event.payload.reason);
      }),
    );
  }

  private async lost(reason: string) {
    this.live = false;
    this.collaborators.clear();
    this.handlers.collaboratorsChanged();
    if (this.closed) return;
    this.handlers.connectionChanged("reconnecting", reason);
    const wait = reason.includes("rate-limit") ? 15000 : Math.min(30000, 1000 * 2 ** this.retry++);
    await new Promise((resolve) => window.setTimeout(resolve, wait));
    if (this.closed) return;
    try {
      await this.join();
      for (const doc of [...this.docs.values()]) {
        if (!this.entities.has(doc.docId)) {
          doc.stop();
          this.docs.delete(doc.docId);
          continue;
        }
        const { missed } = await this.joinDoc(doc.docId, doc.version);
        doc.resume(missed);
      }
      void this.refreshCollaborators();
      this.handlers.connectionChanged("live");
    } catch (error) {
      void this.lost(String(error));
    }
  }

  private async resync(doc: DocSync) {
    try {
      const { missed } = await this.joinDoc(doc.docId, doc.version);
      doc.resume(missed);
    } catch (error) {
      this.reportError(error);
    }
  }

  private handle(name: string, args: any[]) {
    switch (name) {
      case "otUpdateApplied": {
        const update = args[0] as Update;
        const doc = this.docs.get(update.doc);
        if (!doc) return;
        if (!update.op) doc.acknowledged(update.v);
        else if (doc.remote(update) === "gap") void this.resync(doc);
        return;
      }
      case "otUpdateError":
        this.reportError(args[0]);
        return;
      case "clientTracking.clientUpdated": {
        const c = args[0];
        if (c.id === this.publicId) return;
        this.collaborators.set(c.id, { clientId: c.id, userId: c.user_id, name: c.name || c.email, email: c.email, docId: c.doc_id, row: c.row, column: c.column });
        this.handlers.collaboratorsChanged();
        return;
      }
      case "clientTracking.clientDisconnected":
        this.collaborators.delete(args[0]);
        this.handlers.collaboratorsChanged();
        return;
      case "reciveNewDoc":
      case "reciveNewFile":
      case "reciveNewFolder": {
        const type: EntityType = name === "reciveNewDoc" ? "doc" : name === "reciveNewFile" ? "file" : "folder";
        const item = args[1];
        const entity: Entity = { id: item._id, name: item.name, type, parent: args[0] };
        this.entities.set(entity.id, entity);
        if (type === "folder") this.readTree(item, args[0]);
        this.handlers.treeChanged({ kind: "added", entity });
        return;
      }
      case "reciveEntityRename":
      case "reciveEntityMove": {
        const entity = this.entities.get(args[0]);
        if (!entity) return;
        const oldPath = this.path(entity.id);
        if (name === "reciveEntityRename") entity.name = args[1];
        else entity.parent = args[1];
        this.handlers.treeChanged({ kind: name === "reciveEntityRename" ? "renamed" : "moved", entity, oldPath });
        return;
      }
      case "removeEntity": {
        const entity = this.entities.get(args[0]);
        if (!entity) return;
        const oldPath = this.path(entity.id);
        for (const e of [...this.entities.values()]) if (this.path(e.id).startsWith(`${oldPath}/`)) this.entities.delete(e.id);
        this.entities.delete(entity.id);
        this.docs.get(entity.id)?.stop();
        this.docs.delete(entity.id);
        this.handlers.treeChanged({ kind: "removed", entity, oldPath });
        return;
      }
      case "rootDocUpdated":
        this.rootDocId = args[0];
        this.handlers.treeChanged({ kind: "root", docId: args[0] });
        return;
      case "reconnectGracefully":
      case "forceDisconnect":
        void invoke("realtime_disconnect");
        return;
    }
  }

  /** Starts syncing a document that appeared after opening. */
  async addDoc(docId: string): Promise<string> {
    const { text, version } = await this.joinDoc(docId);
    this.docs.set(docId, new DocSync(docId, text, version, this));
    return text;
  }

  async refreshCollaborators() {
    try {
      const [, users] = (await this.emit("clientTracking.getConnectedUsers", [], true)) as [unknown, any[]];
      this.collaborators.clear();
      for (const u of users ?? []) {
        if (u.client_id === this.publicId) continue;
        const name = [u.first_name, u.last_name].filter(Boolean).join(" ") || u.email;
        this.collaborators.set(u.client_id, {
          clientId: u.client_id,
          userId: u.user_id,
          name,
          email: u.email,
          docId: u.cursorData?.doc_id,
          row: u.cursorData?.row,
          column: u.cursorData?.column,
        });
      }
      this.handlers.collaboratorsChanged();
    } catch {
      /* the list fills in from cursor updates */
    }
  }

  updatePosition(docId: string, row: number, column: number) {
    if (this.live) void this.emit("clientTracking.updatePosition", [{ row, column, doc_id: docId }]);
  }

  close() {
    this.closed = true;
    this.live = false;
    for (const doc of this.docs.values()) doc.stop();
    for (const stop of this.unlisten) stop();
    void invoke("realtime_disconnect");
  }
}
