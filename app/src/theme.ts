import { getCurrentWindow } from "@tauri-apps/api/window";
import { HighlightStyle } from "@codemirror/language";
import { tags } from "@lezer/highlight";
import { registerCommand } from "./commands";
import "./theme.css";

export type ThemePreference = "system" | "light" | "dark";

const PREFERENCE_KEY = "uberleaf:theme";
const PDF_KEY = "uberleaf:pdf-dark";
const systemDark = window.matchMedia("(prefers-color-scheme: dark)");

/** Syntax colours come from CSS variables so light and dark share one highlight style. */
export const latexHighlight = HighlightStyle.define([
  { tag: tags.tagName, class: "tok-command" },
  { tag: tags.keyword, class: "tok-math" },
  { tag: [tags.bracket, tags.paren, tags.squareBracket, tags.brace], class: "tok-bracket" },
  { tag: tags.comment, class: "tok-comment" },
  { tag: [tags.atom, tags.string], class: "tok-argument" },
  { tag: tags.number, class: "tok-number" },
  { tag: tags.variableName, class: "tok-variable" },
  { tag: tags.invalid, class: "tok-invalid" },
]);

export function themePreference(): ThemePreference {
  const stored = localStorage.getItem(PREFERENCE_KEY);
  return stored === "light" || stored === "dark" ? stored : "system";
}

function effective(preference: ThemePreference): "light" | "dark" {
  return preference === "system" ? (systemDark.matches ? "dark" : "light") : preference;
}

function apply() {
  const preference = themePreference();
  document.documentElement.dataset.theme = effective(preference);
  document.documentElement.classList.toggle("pdf-dark", localStorage.getItem(PDF_KEY) === "on");
  void getCurrentWindow()
    .setTheme(preference === "system" ? null : preference)
    .catch(() => {});
}

export function setThemePreference(preference: ThemePreference) {
  localStorage.setItem(PREFERENCE_KEY, preference);
  apply();
}

export function setDarkPdf(on: boolean) {
  localStorage.setItem(PDF_KEY, on ? "on" : "off");
  apply();
}

export function initTheme() {
  apply();
  systemDark.addEventListener("change", () => {
    if (themePreference() === "system") apply();
  });
  const choices: [ThemePreference, string][] = [
    ["system", "Appearance: Match System"],
    ["light", "Appearance: Light"],
    ["dark", "Appearance: Dark"],
  ];
  for (const [preference, title] of choices) {
    registerCommand({
      id: `theme.${preference}`,
      title,
      when: () => themePreference() !== preference,
      run: () => setThemePreference(preference),
    });
  }
  registerCommand({
    id: "theme.toggle",
    title: "Appearance: Toggle Light and Dark",
    run: () => setThemePreference(document.documentElement.dataset.theme === "dark" ? "light" : "dark"),
  });
  registerCommand({
    id: "theme.pdf-dark",
    title: "Preview: Dark Pages",
    when: () => localStorage.getItem(PDF_KEY) !== "on",
    run: () => setDarkPdf(true),
  });
  registerCommand({
    id: "theme.pdf-light",
    title: "Preview: Light Pages",
    when: () => localStorage.getItem(PDF_KEY) === "on",
    run: () => setDarkPdf(false),
  });
}
