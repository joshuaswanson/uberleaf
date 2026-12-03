import type { EditorState } from "@codemirror/state";
import { countWords } from "./latex";
import { workspace } from "./projectindex";

const button = document.getElementById("word-count")!;
const popover = document.getElementById("word-popover")!;
const number = new Intl.NumberFormat();

let timer = 0;
let latest: ReturnType<typeof countWords> | null = null;
let currentWords = 0;
let currentPath = "";

function words(n: number): string {
  return n === 1 ? "1 word" : `${number.format(n)} words`;
}

function render() {
  if (!latest) return;
  button.textContent = words(latest.total);
  button.title = `${words(currentWords)} in ${currentPath}`;
  if (!popover.hidden) fillPopover();
}

function row(label: string, value: number, className = ""): HTMLElement {
  const item = document.createElement("li");
  item.className = className;
  const name = document.createElement("span");
  name.className = "word-label";
  name.textContent = label;
  const count = document.createElement("span");
  count.className = "word-number";
  count.textContent = number.format(value);
  item.append(name, count);
  return item;
}

function fillPopover() {
  if (!latest) return;
  const heading = document.createElement("div");
  heading.className = "word-total";
  heading.append(row("Document", latest.total, "is-total"), row(`This file, ${currentPath}`, currentWords));
  const list = document.createElement("ol");
  list.className = "word-sections";
  for (const section of latest.sections) {
    list.append(row(section.title || "Untitled", section.words, `level-${section.level || "none"}`));
  }
  popover.replaceChildren(heading, list);
}

function compute(state?: EditorState) {
  const space = workspace(state);
  latest = countWords(space.root, space.files);
  currentPath = space.current;
  currentWords = latest.perFile.get(space.current) ?? countWords(space.current, new Map([[space.current, space.files.get(space.current) ?? ""]])).total;
  render();
}

/** Recounts shortly after typing stops. */
export function updateWordCount(state?: EditorState) {
  window.clearTimeout(timer);
  timer = window.setTimeout(() => compute(state), 300);
}

function setOpen(open: boolean) {
  popover.hidden = !open;
  button.setAttribute("aria-expanded", String(open));
  if (open) {
    fillPopover();
    const box = button.getBoundingClientRect();
    popover.style.top = `${box.bottom + 6}px`;
    popover.style.right = `${window.innerWidth - box.right}px`;
  }
}

export function initWordCount() {
  button.addEventListener("click", () => setOpen(popover.hidden));
  document.addEventListener("mousedown", (event) => {
    if (!popover.hidden && !popover.contains(event.target as Node) && event.target !== button) setOpen(false);
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !popover.hidden) setOpen(false);
  });
}
