import { bibEntries, countWords, labelsIn, macrosIn, proseWords } from "../src/latex";

let failures = 0;
function check(name: string, actual: unknown, expected: unknown) {
  const a = JSON.stringify(actual);
  const e = JSON.stringify(expected);
  if (a !== e) {
    failures++;
    console.log(`FAIL ${name}\n  got      ${a}\n  expected ${e}`);
  } else {
    console.log(`ok   ${name}`);
  }
}

const doc = String.raw`\documentclass[11pt]{article}
\usepackage{amsmath}
\newcommand{\R}{\mathbb{R}}
\newcommand\vect[1]{\mathbf{#1}}
\begin{document}
\section{Introduction}\label{sec:intro}
Covert channels permit co-resident processes to talk. See \ref{fig:plot} and \cite{smith2020,doe}.
% a commented line with wrods
The value $x^2 + \alpha$ is small, and \[ \int f \] too.
\begin{figure}[t]
  \includegraphics[width=\linewidth]{figures/plot.pdf}
  \caption{A \emph{nice} plot of results}\label{fig:plot}
\end{figure}
\begin{equation}
  E = mc^2 \label{eq:energy}
\end{equation}
\subsection{Setup}
We use \textbf{bold} words.
\input{sections/more}
\end{document}`;

const labels = labelsIn("main.tex", doc);
check("labels", labels.map((l) => [l.key, l.kind, l.context]), [
  ["sec:intro", "section", "Introduction"],
  ["fig:plot", "figure", "A nice plot of results"],
  ["eq:energy", "equation", "E = mc^2"],
]);

check("macros", macrosIn(doc), [{ name: "R", args: 0 }, { name: "vect", args: 1 }]);

const bib = String.raw`@article{smith2020,
  title = {Covert {Channels} in Practice},
  author = "Smith, Jane and Doe, John",
  year = 2020,
  journal = {Journal of Things}
}
@comment{ignored}
@inproceedings{doe, title={Another}, booktitle = {Proc. } # {ICML}, year={2021}}`;
const entries = bibEntries("refs.bib", bib);
check("bib keys", entries.map((e) => e.key), ["smith2020", "doe"]);
check("bib fields", entries[0].fields, { title: "Covert Channels in Practice", author: "Smith, Jane and Doe, John", year: "2020", journal: "Journal of Things" });
check("bib concat", entries[1].fields.booktitle, "Proc. ICML");

const words = proseWords(doc, doc.indexOf("\\begin{document}") + 16).map((w) => w.word);
check("prose skips commands, math, comments, labels", words, [
  "Introduction", "Covert", "channels", "permit", "co", "resident", "processes", "to", "talk", "See", "and",
  "The", "value", "is", "small", "and", "too", "A", "nice", "plot", "of", "results", "Setup", "We", "use", "bold", "words",
]);

const files = new Map([
  ["main.tex", doc],
  ["sections/more.tex", "\\section{More}\nThree more words."],
]);
const count = countWords("main.tex", files);
check("word count total", count.total, 26 + 4);
check("word count sections", count.sections.map((s) => [s.title, s.words]), [["Introduction", 21], ["Setup", 5], ["More", 4]]);
check("word count per file", [...count.perFile], [["main.tex", 26], ["sections/more.tex", 4]]);

process.exit(failures ? 1 : 0);
