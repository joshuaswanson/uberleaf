export type LineChange = { kind: "same" | "added" | "removed"; text: string };

/** A line diff from `before` to `after`, using a longest common subsequence over the lines that differ. */
export function lineDiff(before: string, after: string): LineChange[] {
  const a = before.split("\n");
  const b = after.split("\n");
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const head = a.slice(0, start).map((text) => ({ kind: "same" as const, text }));
  const tail = a.slice(a.length - end).map((text) => ({ kind: "same" as const, text }));
  const x = a.slice(start, a.length - end);
  const y = b.slice(start, b.length - end);
  const middle: LineChange[] = [];
  if (x.length * y.length > 4_000_000) {
    middle.push(...x.map((text) => ({ kind: "removed" as const, text })), ...y.map((text) => ({ kind: "added" as const, text })));
  } else {
    const lcs = Array.from({ length: x.length + 1 }, () => new Uint32Array(y.length + 1));
    for (let i = x.length - 1; i >= 0; i--) {
      for (let j = y.length - 1; j >= 0; j--) {
        lcs[i][j] = x[i] === y[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < x.length || j < y.length) {
      if (i < x.length && j < y.length && x[i] === y[j]) {
        middle.push({ kind: "same", text: x[i++] });
        j++;
      } else if (j < y.length && (i === x.length || lcs[i][j + 1] > lcs[i + 1][j])) {
        middle.push({ kind: "added", text: y[j++] });
      } else {
        middle.push({ kind: "removed", text: x[i++] });
      }
    }
  }
  return [...head, ...middle, ...tail];
}

/** Renders changed lines with a little unchanged context, folding the rest. */
export function renderDiff(changes: LineChange[], context = 3): HTMLElement {
  const body = document.createElement("div");
  body.className = "diff";
  const near = changes.map(() => false);
  changes.forEach((c, n) => {
    if (c.kind === "same") return;
    for (let k = Math.max(0, n - context); k <= Math.min(changes.length - 1, n + context); k++) near[k] = true;
  });
  let folded = 0;
  const flushFold = () => {
    if (folded === 0) return;
    const fold = document.createElement("div");
    fold.className = "diff-fold";
    fold.textContent = `${folded} unchanged line${folded === 1 ? "" : "s"}`;
    body.append(fold);
    folded = 0;
  };
  changes.forEach((c, n) => {
    if (!near[n]) {
      folded++;
      return;
    }
    flushFold();
    const line = document.createElement("div");
    line.className = `diff-line diff-${c.kind}`;
    line.textContent = c.text || " ";
    body.append(line);
  });
  flushFold();
  return body;
}

/**
 * Asks, file by file, whether edits saved on this Mac before syncing should go to Overleaf.
 * Nothing is sent until the person chooses; `decide` runs once per file.
 */
export function reviewSavedEdits(
  files: { path: string; mine: string; theirs: string }[],
  decide: (path: string, upload: boolean) => void,
) {
  document.querySelector(".review")?.remove();
  const sheet = document.createElement("div");
  sheet.className = "review";
  sheet.setAttribute("role", "dialog");
  sheet.setAttribute("aria-label", "Edits saved on this Mac");
  const card = document.createElement("div");
  card.className = "review-card";
  const heading = document.createElement("h2");
  heading.className = "review-title";
  heading.textContent = files.length === 1 ? "1 file has edits saved on this Mac" : `${files.length} files have edits saved on this Mac`;
  const list = document.createElement("div");
  list.className = "review-list";
  let remaining = files.length;

  for (const file of files) {
    const section = document.createElement("section");
    section.className = "review-file";
    const head = document.createElement("header");
    head.className = "review-file-head";
    const name = document.createElement("span");
    name.className = "review-path";
    name.textContent = file.path;
    const choose = (upload: boolean) => {
      decide(file.path, upload);
      section.remove();
      if (--remaining === 0) sheet.remove();
    };
    const discard = document.createElement("button");
    discard.className = "notice-button";
    discard.textContent = "Discard";
    discard.addEventListener("click", () => choose(false));
    const upload = document.createElement("button");
    upload.className = "notice-button primary-ish";
    upload.textContent = "Upload to Overleaf";
    upload.addEventListener("click", () => choose(true));
    head.append(name, discard, upload);
    section.append(head, renderDiff(lineDiff(file.theirs, file.mine)));
    list.append(section);
  }

  const legend = document.createElement("p");
  legend.className = "review-legend";
  legend.innerHTML = '<span class="diff-added">yours</span><span class="diff-removed">Overleaf now</span>';
  card.append(heading, legend, list);
  sheet.append(card);
  document.body.append(sheet);
}
