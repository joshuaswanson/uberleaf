export interface Command {
  id: string;
  title: string;
  /** Shown in the palette, for example "⌘⇧F". */
  shortcut?: string;
  /** Bind the shortcut globally, as `mod+shift+f`; leave out when something else already handles the key. */
  keys?: string;
  /** Unavailable, and hidden from the palette, while this returns false. */
  when?: () => boolean;
  /** A second binding for a command already listed under another id. */
  hidden?: boolean;
  run: () => void;
}

const registry = new Map<string, Command>();

export function registerCommand(command: Command) {
  registry.set(command.id, command);
}

export function unregisterCommands(prefix: string) {
  for (const id of [...registry.keys()]) if (id.startsWith(prefix)) registry.delete(id);
}

export function commands(): Command[] {
  return [...registry.values()].filter((command) => !command.hidden && (command.when?.() ?? true));
}

export function runCommand(id: string) {
  registry.get(id)?.run();
}

function matches(keys: string, event: KeyboardEvent): boolean {
  const parts = keys.toLowerCase().split("+");
  const key = parts.pop()!;
  const want = { meta: parts.includes("mod"), shift: parts.includes("shift"), alt: parts.includes("alt") };
  return (
    event.metaKey === want.meta &&
    event.shiftKey === want.shift &&
    event.altKey === want.alt &&
    !event.ctrlKey &&
    event.key.toLowerCase() === key
  );
}

document.addEventListener(
  "keydown",
  (event) => {
    for (const command of registry.values()) {
      if (command.keys && matches(command.keys, event) && (command.when?.() ?? true)) {
        event.preventDefault();
        event.stopPropagation();
        command.run();
        return;
      }
    }
  },
  { capture: true },
);
