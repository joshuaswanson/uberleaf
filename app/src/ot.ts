/**
 * ShareJS `text` operations, the format Overleaf's real-time service speaks.
 * A component inserts `i` or deletes `d` at `p`, counted in UTF-16 code units,
 * and each component applies to the text left by the one before it.
 */
export type Component = { p: number; i: string } | { p: number; d: string };
export type Op = Component[];

function isInsert(c: Component): c is { p: number; i: string } {
  return "i" in c;
}

function inject(s: string, at: number, inserted: string): string {
  return s.slice(0, at) + inserted + s.slice(at);
}

export function apply(text: string, op: Op): string {
  for (const c of op) {
    if (isInsert(c)) {
      text = inject(text, c.p, c.i);
    } else {
      const deleted = text.slice(c.p, c.p + c.d.length);
      if (deleted !== c.d) throw new Error(`delete of "${c.d}" at ${c.p} does not match "${deleted}"`);
      text = text.slice(0, c.p) + text.slice(c.p + c.d.length);
    }
  }
  return text;
}

/** Appends a component, merging it into the last one where ShareJS would. */
export function append(op: Op, c: Component) {
  if (isInsert(c) ? c.i === "" : c.d === "") return;
  const last = op[op.length - 1];
  if (!last) {
    op.push(c);
  } else if (isInsert(last) && isInsert(c) && last.p <= c.p && c.p <= last.p + last.i.length) {
    op[op.length - 1] = { p: last.p, i: inject(last.i, c.p - last.p, c.i) };
  } else if (!isInsert(last) && !isInsert(c) && c.p <= last.p && last.p <= c.p + c.d.length) {
    op[op.length - 1] = { p: c.p, d: inject(c.d, last.p - c.p, last.d) };
  } else {
    op.push(c);
  }
}

export function compose(a: Op, b: Op): Op {
  const result = a.slice();
  for (const c of b) append(result, c);
  return result;
}

function transformPosition(pos: number, c: Component, insertAfter = false): number {
  if (isInsert(c)) {
    return c.p < pos || (c.p === pos && insertAfter) ? pos + c.i.length : pos;
  }
  if (pos <= c.p) return pos;
  if (pos <= c.p + c.d.length) return c.p;
  return pos - c.d.length;
}

function transformComponent(dest: Op, c: Component, other: Component, side: "left" | "right"): Op {
  if (isInsert(c)) {
    append(dest, { p: transformPosition(c.p, other, side === "right"), i: c.i });
  } else if (isInsert(other)) {
    let s = c.d;
    if (c.p < other.p) {
      append(dest, { p: c.p, d: s.slice(0, other.p - c.p) });
      s = s.slice(other.p - c.p);
    }
    if (s !== "") append(dest, { p: c.p + other.i.length, d: s });
  } else if (c.p >= other.p + other.d.length) {
    append(dest, { p: c.p - other.d.length, d: c.d });
  } else if (c.p + c.d.length <= other.p) {
    append(dest, c);
  } else {
    let d = "";
    if (c.p < other.p) d = c.d.slice(0, other.p - c.p);
    if (c.p + c.d.length > other.p + other.d.length) d += c.d.slice(other.p + other.d.length - c.p);
    const start = Math.max(c.p, other.p);
    const end = Math.min(c.p + c.d.length, other.p + other.d.length);
    if (c.d.slice(start - c.p, end - c.p) !== other.d.slice(start - other.p, end - other.p)) {
      throw new Error("deletes remove different text in the same place");
    }
    if (d !== "") append(dest, { p: transformPosition(c.p, other), d });
  }
  return dest;
}

/**
 * Transforms two concurrent operations against each other: applying `left` then the
 * returned right, or `right` then the returned left, gives the same text.
 */
export function transformX(left: Op, right: Op): [Op, Op] {
  const newRight: Op = [];
  for (let rightComponent of right as (Component | null)[]) {
    const newLeft: Op = [];
    let k = 0;
    while (k < left.length && rightComponent) {
      const next: Op = [];
      transformComponent(newLeft, left[k], rightComponent, "left");
      transformComponent(next, rightComponent, left[k], "right");
      k++;
      if (next.length === 1) {
        rightComponent = next[0];
      } else if (next.length === 0) {
        for (const l of left.slice(k)) append(newLeft, l);
        rightComponent = null;
      } else {
        const [l, r] = transformX(left.slice(k), next);
        for (const c of l) append(newLeft, c);
        for (const c of r) append(newRight, c);
        rightComponent = null;
      }
    }
    if (rightComponent) append(newRight, rightComponent);
    left = newLeft;
  }
  return [left, newRight];
}

/** Moves a cursor position over an operation that was applied before it. */
export function transformCursor(pos: number, op: Op): number {
  for (const c of op) pos = transformPosition(pos, c, true);
  return pos;
}
