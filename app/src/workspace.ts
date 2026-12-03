/** What the navigation features need from the editor: the open document's files and a way to move around them. */
export interface Workspace {
  files(): Map<string, string>;
  root(): string;
  current(): string;
  cursor(): number;
  isProject(): boolean;
  reveal(path: string, from: number, to?: number): void;
  replaceFile(path: string, text: string): void;
}

const listeners = new Set<() => void>();
let scheduled = 0;

export function onWorkspaceChange(listener: () => void) {
  listeners.add(listener);
}

/** Tells listeners the files, the open file or the cursor changed; bursts are coalesced into one frame. */
export function workspaceChanged() {
  if (scheduled) return;
  scheduled = requestAnimationFrame(() => {
    scheduled = 0;
    for (const listener of listeners) listener();
  });
}
