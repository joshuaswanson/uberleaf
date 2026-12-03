//! Reads errors and warnings out of a TeX log, with the file and line each belongs to.

use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub severity: Severity,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub message: String,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// TeX breaks log lines at this many characters; a line exactly this long continues on the next.
const MAX_PRINT_LINE: usize = 79;

fn unwrap_lines(log: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for line in log.lines() {
        current.push_str(line);
        if line.chars().count() != MAX_PRINT_LINE {
            lines.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn looks_like_file(token: &str) -> bool {
    let name = token.rsplit('/').next().unwrap_or(token);
    match name.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && !ext.is_empty() && ext.len() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric()),
        None => false,
    }
}

fn clean_name(token: &str) -> String {
    token.trim_start_matches("./").to_string()
}

/// Tracks which file TeX is reading from the `(file` and `)` it prints as files open and close.
#[derive(Default)]
struct FileStack(Vec<Option<String>>);

impl FileStack {
    fn scan(&mut self, line: &str) {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '(' => {
                    let token: String = chars[i + 1..]
                        .iter()
                        .take_while(|c| !c.is_whitespace() && !matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>'))
                        .collect();
                    i += token.chars().count();
                    self.0.push(looks_like_file(&token).then(|| clean_name(&token)));
                }
                ')' => {
                    self.0.pop();
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn current(&self) -> Option<String> {
        self.0.iter().rev().find_map(|f| f.clone())
    }
}

fn number_after(text: &str, marker: &str) -> Option<u32> {
    let at = text.find(marker)? + marker.len();
    let digits: String = text[at..].chars().skip_while(|c| c.is_whitespace()).take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn warning_message(line: &str) -> Option<String> {
    let at = line.find(" Warning: ")?;
    let source = &line[..at];
    if !(source.starts_with("LaTeX") || source.starts_with("Package ") || source.starts_with("Class ") || source == "pdfTeX") {
        return None;
    }
    let message = line[at + " Warning: ".len()..].trim();
    let ignored = ["There were undefined references", "Label(s) may have changed", "There were multiply-defined labels"];
    if ignored.iter().any(|i| message.starts_with(i)) {
        return None;
    }
    let message = match message.find(" on input line") {
        Some(end) => &message[..end],
        None => message.trim_end_matches('.'),
    };
    let label = if let Some(package) = source.strip_prefix("Package ") { format!("{package}: ") } else { String::new() };
    Some(format!("{label}{message}"))
}

pub fn problems_in_log(log: &[u8]) -> Vec<Problem> {
    let text = String::from_utf8_lossy(log);
    let lines = unwrap_lines(&text);
    let mut stack = FileStack::default();
    let mut problems: Vec<Problem> = Vec::new();
    let mut skipping = false;
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        if skipping {
            skipping = !line.trim().is_empty();
            i += 1;
            continue;
        }
        if let Some(message) = line.strip_prefix("! ") {
            let location = lines[i + 1..].iter().take(12).find_map(|l| {
                let rest = l.strip_prefix("l.")?;
                rest.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
            });
            if !message.starts_with("Emergency stop") && !message.starts_with(" ==> Fatal error") {
                problems.push(Problem { severity: Severity::Error, file: stack.current(), line: location, message: message.trim_end_matches('.').to_string() });
            }
            skipping = true;
        } else if line.starts_with("Overfull \\") || line.starts_with("Underfull \\") {
            let line_number = number_after(line, "at lines ").or_else(|| number_after(line, "at line "));
            let message = line.split(" in paragraph").next().unwrap_or(line);
            let message = message.split(" detected at").next().unwrap_or(message);
            let message = message.split(" has occurred").next().unwrap_or(message);
            problems.push(Problem { severity: Severity::Warning, file: stack.current(), line: line_number, message: message.to_string() });
            skipping = true;
        } else if let Some(message) = warning_message(line) {
            let mut full = line.clone();
            let mut j = i + 1;
            while j < lines.len() && lines[j].starts_with('(') && lines[j].contains(")  ") {
                full.push(' ');
                full.push_str(lines[j].split_once(")").map_or("", |(_, rest)| rest.trim()));
                j += 1;
            }
            let message = if j > i + 1 { warning_message(&full).unwrap_or(message) } else { message };
            problems.push(Problem { severity: Severity::Warning, file: stack.current(), line: number_after(&full, "on input line"), message });
            i = j;
            continue;
        } else {
            stack.scan(line);
        }
        i += 1;
    }
    problems.dedup();
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "This is pdfTeX, Version 3.141592653-2.6-1.40.29 (preloaded format=pdflatex 2026.12.3)  3 DEC 2026 23:33
entering extended mode
**&pdflatex t
(t.tex
LaTeX2e <2022-11-01> patch level 1
L3 programming layer <2023-02-22> (article.cls
Document Class: article 2022/07/02 v1.4n Standard LaTeX document class
(size10.clo
File: size10.clo 2022/07/02 v1.4n Standard LaTeX file (size option)
)
) (l3backend-pdftex.def
)

LaTeX Warning: Reference `sec:missing' on page 1 undefined on input line 4.


LaTeX Warning: Citation `nobody' on page 1 undefined on input line 4.

(sections/a.tex
! Undefined control sequence.
l.2 \\undefinedcommand
                      here (unbalanced
The control sequence at the end of the top line
of your error message was never \\def'ed. If you have
misspelled it (e.g., `\\hobx'), type `I' and the correct

)
Overfull \\hbox (158.77806pt too wide) detected at line 6
\\OT1/cmr/m/n/10 This is way too wide for the box (really
 []


Package natbib Warning: Citation `x' on page 1 undefined on input line 9.

[1

{/usr/local/texlive/2023/texmf-var/fonts/map/pdftex/updmap/pdftex.map}]
(t.aux)

LaTeX Warning: There were undefined references.

 )
";

    #[test]
    fn attributes_problems_to_files_and_lines() {
        let problems = problems_in_log(LOG.as_bytes());
        let summary: Vec<_> = problems
            .iter()
            .map(|p| (p.severity, p.file.as_deref(), p.line, p.message.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Severity::Warning, Some("t.tex"), Some(4), "Reference `sec:missing' on page 1 undefined"),
                (Severity::Warning, Some("t.tex"), Some(4), "Citation `nobody' on page 1 undefined"),
                (Severity::Error, Some("sections/a.tex"), Some(2), "Undefined control sequence"),
                (Severity::Warning, Some("t.tex"), Some(6), "Overfull \\hbox (158.77806pt too wide)"),
                (Severity::Warning, Some("t.tex"), Some(9), "natbib: Citation `x' on page 1 undefined"),
            ]
        );
    }

    #[test]
    fn rejoins_lines_tex_wrapped() {
        let long = format!("({}\n{}", "a".repeat(78), "b/c.tex\n! Oops.\nl.7 x\n");
        let problems = problems_in_log(long.as_bytes());
        assert_eq!(problems[0].line, Some(7));
        assert_eq!(problems[0].file.as_deref(), Some(format!("{}b/c.tex", "a".repeat(78)).as_str()));
    }
}
