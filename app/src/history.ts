import { invoke } from "@tauri-apps/api/core";
import { renderDiff, type LineChange } from "./review";

interface HistoryUser {
  id: string;
  first_name?: string;
  last_name?: string;
  email?: string;
}

interface HistoryUpdate {
  fromV: number;
  toV: number;
  meta: { start_ts: number; end_ts: number; users: (HistoryUser | null)[]; origin?: { kind: string } };
  pathnames: string[];
  project_ops: { add?: { pathname: string }; remove?: { pathname: string }; rename?: { pathname: string; newPathname: string }; atV: number }[];
  labels: { comment: string }[];
}

type DiffPart = { u?: string; i?: string; d?: string };

const button = document.getElementById("history-toggle") as HTMLButtonElement | null;
let panel: HTMLElement | null = null;
let projectId: string | null = null;

function request<T>(path: string, method = "GET", body?: unknown): Promise<T> {
  return invoke<T>("overleaf_request", { method, path: `/project/${projectId}${path}`, body: body ?? null });
}

function who(update: HistoryUpdate): string {
  const names = update.meta.users.filter(Boolean).map((u) => [u!.first_name, u!.last_name].filter(Boolean).join(" ") || u!.email || "Someone");
  if (names.length > 0) return [...new Set(names)].join(", ");
  return update.meta.origin?.kind ? `Through ${update.meta.origin.kind}` : "Someone";
}

function when(ms: number): string {
  const date = new Date(ms);
  const today = new Date();
  const time = date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (date.toDateString() === today.toDateString()) return time;
  return `${date.toLocaleDateString([], { month: "short", day: "numeric", year: date.getFullYear() === today.getFullYear() ? undefined : "numeric" })}, ${time}`;
}

function describeOps(update: HistoryUpdate): string[] {
  return update.project_ops.map((op) =>
    op.add ? `Added ${op.add.pathname}` : op.remove ? `Deleted ${op.remove.pathname}` : op.rename ? `Renamed ${op.rename.pathname} to ${op.rename.newPathname}` : "",
  );
}

/** Overleaf's diff parts as whole lines, so they read like the saved-edits review. */
function toLines(parts: DiffPart[]): LineChange[] {
  const lines: LineChange[] = [];
  let before = "";
  let after = "";
  let changed = false;
  const flush = (last: boolean) => {
    const a = before.split("\n");
    const b = after.split("\n");
    const keepA = last ? a : a.slice(0, -1);
    const keepB = last ? b : b.slice(0, -1);
    if (!changed) {
      lines.push(...keepB.map((text) => ({ kind: "same" as const, text })));
    } else {
      lines.push(...keepA.map((text) => ({ kind: "removed" as const, text })), ...keepB.map((text) => ({ kind: "added" as const, text })));
    }
    before = last ? "" : a[a.length - 1];
    after = last ? "" : b[b.length - 1];
    changed = false;
  };
  for (const part of parts) {
    const text = part.u ?? part.i ?? part.d ?? "";
    for (const [n, piece] of text.split("\n").entries()) {
      if (n > 0) {
        before += "\n";
        after += "\n";
        flush(false);
      }
      if (part.u !== undefined) {
        before += piece;
        after += piece;
      } else if (part.i !== undefined) {
        after += piece;
        changed ||= piece.length > 0;
      } else {
        before += piece;
        changed ||= piece.length > 0;
      }
    }
  }
  flush(true);
  return lines;
}

function close() {
  panel?.remove();
  panel = null;
  button?.setAttribute("aria-pressed", "false");
}

async function open(onRestored: (pathname: string) => void) {
  const host = document.querySelector(".workspace")!;
  panel = document.createElement("section");
  panel.className = "history";
  panel.setAttribute("aria-label", "History");
  const list = document.createElement("ol");
  list.className = "history-list";
  const detail = document.createElement("div");
  detail.className = "history-detail";
  const empty = document.createElement("p");
  empty.className = "history-empty";
  empty.textContent = "Pick a change to see it";
  detail.append(empty);
  panel.append(list, detail);
  host.append(panel);
  button?.setAttribute("aria-pressed", "true");

  const more = document.createElement("button");
  more.className = "history-more";
  more.textContent = "Earlier changes";
  let before: number | undefined;

  const show = async (update: HistoryUpdate, row: HTMLElement) => {
    list.querySelectorAll("[aria-current]").forEach((e) => e.removeAttribute("aria-current"));
    row.setAttribute("aria-current", "true");
    detail.replaceChildren();
    for (const line of describeOps(update).filter(Boolean)) {
      const op = document.createElement("p");
      op.className = "history-op";
      op.textContent = line;
      detail.append(op);
    }
    for (const pathname of update.pathnames) {
      const section = document.createElement("section");
      section.className = "history-file";
      const head = document.createElement("header");
      head.className = "review-file-head";
      const name = document.createElement("span");
      name.className = "review-path";
      name.textContent = pathname;
      const restore = document.createElement("button");
      restore.className = "notice-button";
      restore.textContent = "Restore this version";
      restore.addEventListener("click", async () => {
        if (!restore.dataset.armed) {
          restore.dataset.armed = "true";
          restore.textContent = `Replace ${pathname} on Overleaf`;
          return;
        }
        restore.disabled = true;
        restore.textContent = "Restoring";
        try {
          await request("/revert_file", "POST", { version: update.toV, pathname });
          restore.textContent = "Restored";
          onRestored(pathname);
        } catch (error) {
          restore.textContent = `Couldn't restore: ${error}`;
        }
      });
      head.append(name, restore);
      const body = document.createElement("div");
      body.className = "history-loading";
      body.textContent = "Loading";
      section.append(head, body);
      detail.append(section);
      try {
        const query = `pathname=${encodeURIComponent(pathname)}&from=${update.fromV}&to=${update.toV}`;
        const result = await request<{ diff: DiffPart[] | { binary: true } }>(`/diff?${query}`);
        body.replaceWith(
          Array.isArray(result.diff) ? renderDiff(toLines(result.diff)) : Object.assign(document.createElement("p"), { className: "history-empty", textContent: "Binary file" }),
        );
      } catch (error) {
        body.textContent = `Couldn't load this change: ${error}`;
      }
    }
  };

  const load = async () => {
    more.disabled = true;
    try {
      const page = await request<{ updates: HistoryUpdate[]; nextBeforeTimestamp?: number }>(
        `/updates?min_count=25${before ? `&before=${before}` : ""}`,
      );
      for (const update of page.updates) {
        const item = document.createElement("li");
        const row = document.createElement("button");
        row.className = "history-row";
        const top = document.createElement("span");
        top.className = "history-when";
        top.textContent = when(update.meta.end_ts);
        const by = document.createElement("span");
        by.className = "history-who";
        by.textContent = who(update);
        const files = document.createElement("span");
        files.className = "history-files";
        files.textContent = [...update.pathnames, ...describeOps(update)].filter(Boolean).join(", ");
        row.append(top, by, files);
        for (const label of update.labels) {
          const tag = document.createElement("span");
          tag.className = "history-label";
          tag.textContent = label.comment;
          row.append(tag);
        }
        row.addEventListener("click", () => void show(update, row));
        item.append(row);
        list.append(item);
      }
      before = page.nextBeforeTimestamp;
      more.remove();
      if (before) list.append(more);
    } catch (error) {
      const failed = document.createElement("li");
      failed.className = "history-empty";
      failed.textContent = `Couldn't load history: ${error}`;
      list.append(failed);
    } finally {
      more.disabled = false;
    }
  };
  more.addEventListener("click", () => void load());
  await load();
}

/** Shows the history button for an Overleaf project, or hides it for the scratch document. */
export function setHistoryProject(id: string | null, onRestored: (pathname: string) => void = () => {}) {
  close();
  projectId = id;
  if (!button) return;
  button.hidden = id === null;
  button.onclick = () => (panel ? close() : void open(onRestored));
}

window.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && panel) close();
});
