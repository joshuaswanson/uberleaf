import assert from "node:assert/strict";

const timers = { setTimeout: () => 0, clearTimeout: () => {} };
(globalThis as any).window = timers;

const { DocSync, decodeLines, diffOp } = await import("../src/realtime");
const { apply, transformX } = await import("../src/ot");
const { lineDiff } = await import("../src/review");
type Op = import("../src/ot").Op;

assert.equal(decodeLines(["cafÃ©", "x"]), "café\nx");
assert.equal(decodeLines(["already ü"]), "already ü");
assert.equal(decodeLines(["ÿþ"]), "ÿþ");
for (const [a, b] of [["abc", "abXc"], ["hello world", "hello"], ["", "new"], ["same", "same"], ["aaa", "aa"]]) {
  assert.equal(apply(a, diffOp(a, b)), b);
}
assert.deepEqual(
  lineDiff("a\nb\nc", "a\nB\nc\nd").map((l) => `${l.kind[0]}${l.text}`),
  ["sa", "rb", "aB", "sc", "ad"],
);

let state = 7;
const random = () => (state = (state * 1103515245 + 12345) % 2 ** 31) / 2 ** 31;

interface Sent {
  op: Op;
  v: number;
  dupIfSource?: string[];
}

/** Overleaf's document updater: transforms each update over what it missed, then broadcasts. */
class Server {
  text: string;
  history: { op: Op; source: string }[] = [];
  inboxes = new Map<string, Sent[]>();
  outboxes = new Map<string, any[]>();

  constructor(text: string) {
    this.text = text;
  }

  receive(source: string) {
    const update = this.inboxes.get(source)!.shift()!;
    if (update.dupIfSource?.some((s) => this.history.slice(update.v).some((h) => h.source === s))) {
      this.outboxes.get(source)!.push({ v: this.history.length - 1 });
      return;
    }
    let op = update.op;
    for (const h of this.history.slice(update.v)) [op] = transformX(op, h.op);
    this.text = apply(this.text, op);
    const v = this.history.length;
    this.history.push({ op, source });
    for (const [client, outbox] of this.outboxes) {
      outbox.push(client === source ? { v } : { v, op, meta: { source } });
    }
  }
}

function client(server: Server, id: string) {
  server.inboxes.set(id, []);
  server.outboxes.set(id, []);
  const project = {
    live: true,
    publicId: id,
    handlers: { remoteOp: () => {}, docSynced: () => {} },
    emit: (_name: string, args: any[]) => {
      server.inboxes.get(id)!.push(structuredClone(args[1]));
      return Promise.resolve([null]);
    },
    reportError: (e: unknown) => assert.fail(String(e)),
  };
  return new DocSync("doc", server.text, server.history.length, project as any);
}

function randomEdit(text: string): Op {
  const p = Math.floor(random() * (text.length + 1));
  if (random() < 0.4 && p < text.length) return [{ p, d: text.slice(p, p + 1 + Math.floor(random() * Math.min(3, text.length - p))) }];
  return [{ p, i: ["x", "ü", "\n", "😀", "ab"][Math.floor(random() * 5)] }];
}

for (let round = 0; round < 300; round++) {
  const server = new Server("Shared paper\nabstract");
  const ids = ["alice", "bob", "carol"];
  const clients = new Map(ids.map((id) => [id, client(server, id)]));
  for (let step = 0; step < 120; step++) {
    const id = ids[Math.floor(random() * ids.length)];
    const doc = clients.get(id)!;
    const roll = random();
    if (roll < 0.4) doc.local(randomEdit(doc.text));
    else if (roll < 0.7 && server.inboxes.get(id)!.length) server.receive(id);
    else if (server.outboxes.get(id)!.length) {
      const message = server.outboxes.get(id)!.shift()!;
      if (message.op) assert.equal(doc.remote({ doc: "doc", ...message }), "applied");
      else doc.acknowledged(message.v);
    }
  }
  for (let busy = true; busy; ) {
    busy = false;
    for (const id of ids) {
      while (server.inboxes.get(id)!.length) (server.receive(id), (busy = true));
      while (server.outboxes.get(id)!.length) {
        busy = true;
        const message = server.outboxes.get(id)!.shift()!;
        if (message.op) clients.get(id)!.remote({ doc: "doc", ...message });
        else clients.get(id)!.acknowledged(message.v);
      }
    }
  }
  for (const [id, doc] of clients) {
    assert.ok(doc.synced, `${id} still has unsent edits`);
    assert.equal(doc.text, server.text, `${id} diverged in round ${round}`);
    assert.equal(doc.version, server.history.length);
  }
}
console.log("sync: all tests passed");
