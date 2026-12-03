import {
  autocompletion,
  snippet,
  snippetCompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { projectIndex, workspace } from "./projectindex";

const COMMANDS: [string, string, string][] = [
  ["section", "\\section{${title}}", "Section heading"],
  ["subsection", "\\subsection{${title}}", "Subsection heading"],
  ["subsubsection", "\\subsubsection{${title}}", "Subsubsection heading"],
  ["chapter", "\\chapter{${title}}", "Chapter heading"],
  ["paragraph", "\\paragraph{${title}}", "Run-in paragraph heading"],
  ["section*", "\\section*{${title}}", "Unnumbered section"],
  ["label", "\\label{${key}}", "Label for cross-references"],
  ["ref", "\\ref{${key}}", "Reference a label"],
  ["eqref", "\\eqref{${key}}", "Reference an equation"],
  ["cref", "\\cref{${key}}", "Clever reference"],
  ["Cref", "\\Cref{${key}}", "Clever reference, capitalised"],
  ["autoref", "\\autoref{${key}}", "Reference with its name"],
  ["pageref", "\\pageref{${key}}", "Page of a label"],
  ["cite", "\\cite{${key}}", "Citation"],
  ["citep", "\\citep{${key}}", "Parenthetical citation"],
  ["citet", "\\citet{${key}}", "Textual citation"],
  ["footnote", "\\footnote{${text}}", "Footnote"],
  ["emph", "\\emph{${text}}", "Emphasis"],
  ["textbf", "\\textbf{${text}}", "Bold"],
  ["textit", "\\textit{${text}}", "Italic"],
  ["texttt", "\\texttt{${text}}", "Monospace"],
  ["textsc", "\\textsc{${text}}", "Small caps"],
  ["underline", "\\underline{${text}}", "Underline"],
  ["frac", "\\frac{${num}}{${den}}", "Fraction"],
  ["dfrac", "\\dfrac{${num}}{${den}}", "Display-style fraction"],
  ["sqrt", "\\sqrt{${x}}", "Square root"],
  ["sum", "\\sum_{${i=1}}^{${n}}", "Sum"],
  ["prod", "\\prod_{${i=1}}^{${n}}", "Product"],
  ["int", "\\int_{${a}}^{${b}}", "Integral"],
  ["lim", "\\lim_{${n \\to \\infty}}", "Limit"],
  ["left(", "\\left( ${} \\right)", "Sized parentheses"],
  ["left[", "\\left[ ${} \\right]", "Sized brackets"],
  ["mathbb", "\\mathbb{${R}}", "Blackboard bold"],
  ["mathcal", "\\mathcal{${L}}", "Calligraphic"],
  ["mathbf", "\\mathbf{${x}}", "Bold math"],
  ["mathrm", "\\mathrm{${text}}", "Upright math"],
  ["text", "\\text{${text}}", "Text in math"],
  ["operatorname", "\\operatorname{${name}}", "Operator name"],
  ["hat", "\\hat{${x}}", "Hat accent"],
  ["bar", "\\bar{${x}}", "Bar accent"],
  ["tilde", "\\tilde{${x}}", "Tilde accent"],
  ["vec", "\\vec{${x}}", "Vector arrow"],
  ["overline", "\\overline{${x}}", "Overline"],
  ["usepackage", "\\usepackage{${package}}", "Load a package"],
  ["documentclass", "\\documentclass{${article}}", "Document class"],
  ["input", "\\input{${file}}", "Include a file"],
  ["include", "\\include{${file}}", "Include a file on a new page"],
  ["includegraphics", "\\includegraphics[width=${\\linewidth}]{${file}}", "Insert an image"],
  ["caption", "\\caption{${text}}", "Caption"],
  ["item", "\\item ${}", "List item"],
  ["href", "\\href{${url}}{${text}}", "Link"],
  ["url", "\\url{${url}}", "URL"],
  ["newcommand", "\\newcommand{\\${name}}[${1}]{${definition}}", "Define a command"],
  ["renewcommand", "\\renewcommand{\\${name}}{${definition}}", "Redefine a command"],
  ["bibliography", "\\bibliography{${file}}", "BibTeX bibliography"],
  ["bibliographystyle", "\\bibliographystyle{${plain}}", "Bibliography style"],
  ["maketitle", "\\maketitle", "Typeset the title"],
  ["tableofcontents", "\\tableofcontents", "Table of contents"],
  ["title", "\\title{${title}}", "Document title"],
  ["author", "\\author{${name}}", "Document author"],
  ["date", "\\date{${\\today}}", "Document date"],
  ["today", "\\today", "Today's date"],
  ["vspace", "\\vspace{${1em}}", "Vertical space"],
  ["hspace", "\\hspace{${1em}}", "Horizontal space"],
  ["noindent", "\\noindent", "No paragraph indent"],
  ["newpage", "\\newpage", "Page break"],
  ["clearpage", "\\clearpage", "Page break, flushing floats"],
  ["centering", "\\centering", "Centre the content"],
  ["textwidth", "\\textwidth", "Width of the text block"],
  ["linewidth", "\\linewidth", "Width of the current line"],
  ["alpha", "\\alpha", "α"], ["beta", "\\beta", "β"], ["gamma", "\\gamma", "γ"], ["delta", "\\delta", "δ"],
  ["epsilon", "\\epsilon", "ε"], ["varepsilon", "\\varepsilon", "ε"], ["theta", "\\theta", "θ"], ["lambda", "\\lambda", "λ"],
  ["mu", "\\mu", "μ"], ["pi", "\\pi", "π"], ["sigma", "\\sigma", "σ"], ["tau", "\\tau", "τ"], ["phi", "\\phi", "φ"],
  ["varphi", "\\varphi", "φ"], ["omega", "\\omega", "ω"], ["Gamma", "\\Gamma", "Γ"], ["Delta", "\\Delta", "Δ"],
  ["Theta", "\\Theta", "Θ"], ["Lambda", "\\Lambda", "Λ"], ["Sigma", "\\Sigma", "Σ"], ["Phi", "\\Phi", "Φ"], ["Omega", "\\Omega", "Ω"],
  ["infty", "\\infty", "∞"], ["partial", "\\partial", "∂"], ["nabla", "\\nabla", "∇"], ["cdot", "\\cdot", "·"],
  ["cdots", "\\cdots", "⋯"], ["ldots", "\\ldots", "…"], ["times", "\\times", "×"], ["leq", "\\leq", "≤"], ["geq", "\\geq", "≥"],
  ["neq", "\\neq", "≠"], ["approx", "\\approx", "≈"], ["sim", "\\sim", "∼"], ["in", "\\in", "∈"], ["subseteq", "\\subseteq", "⊆"],
  ["rightarrow", "\\rightarrow", "→"], ["Rightarrow", "\\Rightarrow", "⇒"], ["leftarrow", "\\leftarrow", "←"],
  ["mapsto", "\\mapsto", "↦"], ["forall", "\\forall", "∀"], ["exists", "\\exists", "∃"], ["mid", "\\mid", "∣"],
];

const ENVIRONMENTS: [string, string][] = [
  ["itemize", "\t\\item ${}"],
  ["enumerate", "\t\\item ${}"],
  ["description", "\t\\item[${term}] ${}"],
  ["equation", "\t${}"],
  ["equation*", "\t${}"],
  ["align", "\t${} &= ${} \\\\"],
  ["align*", "\t${} &= ${} \\\\"],
  ["gather", "\t${}"],
  ["multline", "\t${}"],
  ["cases", "\t${} & \\text{if } ${} \\\\"],
  ["figure", "\t\\centering\n\t\\includegraphics[width=\\linewidth]{${file}}\n\t\\caption{${caption}}\n\t\\label{fig:${label}}"],
  ["table", "\t\\centering\n\t\\caption{${caption}}\n\t\\label{tab:${label}}\n\t\\begin{tabular}{${ll}}\n\t\t${}\n\t\\end{tabular}"],
  ["tabular", "\t${}"],
  ["center", "\t${}"],
  ["minipage", "\t${}"],
  ["abstract", "\t${}"],
  ["quote", "\t${}"],
  ["verbatim", "${}"],
  ["theorem", "\t${}"],
  ["lemma", "\t${}"],
  ["proof", "\t${}"],
  ["definition", "\t${}"],
  ["corollary", "\t${}"],
  ["proposition", "\t${}"],
  ["remark", "\t${}"],
  ["example", "\t${}"],
  ["algorithm", "\t\\caption{${caption}}\n\t\\begin{algorithmic}\n\t\t\\State ${}\n\t\\end{algorithmic}"],
  ["algorithmic", "\t\\State ${}"],
  ["tikzpicture", "\t${}"],
  ["matrix", "\t${}"],
  ["pmatrix", "\t${}"],
  ["bmatrix", "\t${}"],
  ["subfigure", "\t${}"],
  ["frame", "\t\\frametitle{${title}}\n\t${}"],
  ["document", "${}"],
];

const PACKAGES = [
  "amsmath", "amssymb", "amsthm", "mathtools", "graphicx", "xcolor", "hyperref", "cleveref", "booktabs", "geometry",
  "natbib", "biblatex", "caption", "subcaption", "microtype", "fontenc", "inputenc", "babel", "csquotes", "enumitem",
  "listings", "minted", "algorithm", "algorithmic", "algpseudocode", "algorithm2e", "tikz", "pgfplots", "siunitx", "multirow",
  "array", "tabularx", "longtable", "float", "wrapfig", "url", "xspace", "todonotes", "lipsum", "bm", "bbm", "dsfont",
  "times", "mathptmx", "lmodern", "palatino", "fancyhdr", "titlesec", "setspace", "parskip", "appendix", "authblk",
  "makecell", "threeparttable", "adjustbox", "soul", "ulem", "nicefrac", "units", "physics", "braket", "tcolorbox",
  "mdframed", "framed", "verbatim", "comment", "import", "subfiles", "standalone", "etoolbox", "xparse", "ifthen", "calc",
];

function commandCompletions(): Completion[] {
  const index = projectIndex(workspace());
  const seen = new Set<string>();
  const completions: Completion[] = [];
  for (const [name, template, detail] of COMMANDS) {
    seen.add(name);
    completions.push(snippetCompletion(template, { label: `\\${name}`, detail, type: "keyword" }));
  }
  for (const macro of index.macros) {
    if (seen.has(macro.name)) continue;
    seen.add(macro.name);
    const args = Array.from({ length: macro.args }, (_, i) => `{\${${i + 1}}}`).join("");
    completions.push(snippetCompletion(`\\${macro.name}${args}`, { label: `\\${macro.name}`, detail: "defined in this project", type: "function", boost: 1 }));
  }
  completions.push(snippetCompletion("\\begin{${1:environment}}\n\t${2}\n\\end{${1:environment}}", { label: "\\begin", detail: "Environment", type: "keyword" }));
  return completions;
}

function environmentCompletions(closing: boolean, typed: string): Completion[] {
  const known = new Map(ENVIRONMENTS);
  for (const name of projectIndex(workspace()).environments) if (!known.has(name) && name !== typed) known.set(name, "\t${}");
  return [...known].map(([name, body]) => {
    if (closing) return { label: name, type: "type" };
    const insert = snippet(`${name}}\n${body}\n\\end{${name}}`);
    return {
      label: name,
      type: "type",
      apply: (view, completion, from, to) => {
        const brace = view.state.sliceDoc(to, to + 1) === "}" ? 1 : 0;
        insert(view, completion, from, to + brace);
      },
    };
  });
}

function fileCompletions(command: string): Completion[] {
  const space = workspace();
  const images = /\.(png|jpe?g|pdf|eps|svg|gif)$/i;
  const wanted = (path: string) =>
    command === "includegraphics" ? images.test(path) : /bib/.test(command) || command === "addbibresource" ? /\.bib$/i.test(path) : /\.tex$/i.test(path) && path !== space.root;
  return space.paths.filter(wanted).map((path) => ({
    label: command === "includegraphics" || command === "addbibresource" ? path : path.replace(/\.(tex|bib)$/i, ""),
    detail: command === "includegraphics" ? "image" : undefined,
    type: "text",
  }));
}

function citationInfo(fields: Record<string, string>): string {
  return [fields.author, fields.year, fields.journal ?? fields.booktitle].filter(Boolean).join(" · ");
}

function latexCompletions(context: CompletionContext): CompletionResult | null {
  const line = context.state.doc.lineAt(context.pos);
  const before = line.text.slice(0, context.pos - line.from);

  const ref = /\\(?:ref|eqref|cref|Cref|autoref|pageref|nameref|vref|labelcref)\*?\{(?:[^}]*,)?([^},]*)$/.exec(before);
  if (ref) {
    const labels = projectIndex(workspace(context.state)).labels;
    return {
      from: context.pos - ref[1].length,
      options: labels.map((l) => ({ label: l.key, detail: l.kind, info: l.context || undefined, type: "variable" })),
      validFor: /^[^},]*$/,
    };
  }

  const cite = /\\(?:[a-zA-Z]*cite[a-zA-Z]*|nocite)\*?(?:\[[^\]]*\])*\{(?:[^}]*,)?\s*([^},]*)$/.exec(before);
  if (cite) {
    const entries = projectIndex(workspace(context.state)).bib;
    return {
      from: context.pos - cite[1].length,
      options: entries.map((e) => ({
        label: e.key,
        detail: e.fields.year,
        info: () => {
          const box = document.createElement("div");
          box.className = "cm-bib-info";
          const title = document.createElement("strong");
          title.textContent = e.fields.title ?? e.key;
          const meta = document.createElement("div");
          meta.textContent = citationInfo(e.fields);
          box.append(title, meta);
          return box;
        },
        type: "text",
      })),
      validFor: /^[^},]*$/,
    };
  }

  const file = /\\(input|include|includegraphics|bibliography|addbibresource|subfile|includeonly)(?:\[[^\]]*\])?\{(?:[^}]*,)?([^},]*)$/.exec(before);
  if (file) {
    return { from: context.pos - file[2].length, options: fileCompletions(file[1]), validFor: /^[^},]*$/ };
  }

  const pkg = /\\(?:usepackage|RequirePackage)(?:\[[^\]]*\])?\{(?:[^}]*,)?\s*([^},]*)$/.exec(before);
  if (pkg) {
    return { from: context.pos - pkg[1].length, options: PACKAGES.map((p) => ({ label: p, type: "namespace" })), validFor: /^[\w-]*$/ };
  }

  const env = /\\(begin|end)\{([^}]*)$/.exec(before);
  if (env) {
    const closing = env[1] === "end";
    return { from: context.pos - env[2].length, options: environmentCompletions(closing, env[2]), validFor: /^[\w*]*$/ };
  }

  const command = context.matchBefore(/\\[a-zA-Z]*\*?/);
  if (command && (command.from < command.to || context.explicit)) {
    return { from: command.from, options: commandCompletions(), validFor: /^\\[a-zA-Z]*\*?$/ };
  }
  return null;
}

export const latexAutocomplete = autocompletion({
  override: [latexCompletions],
  icons: false,
  activateOnTypingDelay: 40,
});
