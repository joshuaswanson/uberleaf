use std::path::PathBuf;
use std::sync::Arc;

use uberleaf_tex::pdftex::Tex;
use uberleaf_tex::runtime::{Runtime, Vfs};
use uberleaf_tex::texlive::TexLive;

/// Typesets a job and prints its source map: every glyph run with the source text it
/// claims to come from, then answers `file:line:column` queries given after the job name.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let workdir = PathBuf::from(&args[1]);
    let pool = std::fs::read(&args[2]).unwrap();
    let job = &args[3];
    let mut vfs = Vfs::default();
    vfs.search_dirs = vec![workdir.clone()];
    vfs.output_dir = Some(workdir.clone());
    vfs.files.insert("TEX.POOL".into(), Arc::new(pool));
    vfs.texlive = TexLive::discover().map(Arc::new);
    let mut tex = Tex::new(Runtime::new(vfs, format!("&pdflatex {job}\n").as_bytes()));
    tex.run();
    let index = tex.sync_index();
    let source_line = |file: &str, line: u32| -> String {
        std::fs::read_to_string(workdir.join(file))
            .ok()
            .and_then(|text| text.lines().nth(line.saturating_sub(1) as usize).map(str::to_string))
            .unwrap_or_default()
    };
    for (page, runs) in index.pages.iter().enumerate() {
        for run in runs.iter() {
            let file = &index.files[run.file as usize - 1];
            if file.starts_with('/') {
                continue;
            }
            let line = source_line(file, run.line);
            let text = if run.first_column <= run.last_column && (run.last_column as usize) < line.len() {
                line[run.first_column as usize..=run.last_column as usize].to_string()
            } else {
                String::from("?")
            };
            println!(
                "p{} {}:{}:{}-{} x={:.1}..{:.1} y={:.1} {:?}",
                page + 1,
                file,
                run.line,
                run.first_column,
                run.last_column,
                run.left as f64 / 65781.76,
                run.right as f64 / 65781.76,
                run.baseline as f64 / 65781.76,
                text
            );
        }
    }
    for query in &args[4..] {
        let parts: Vec<&str> = query.split(':').collect();
        let spot = index.to_pdf(parts[0], parts[1].parse().unwrap(), parts.get(2).map(|c| c.parse().unwrap()));
        println!("view {query} -> {spot:?}");
        if let Some(spot) = spot {
            let back = index.to_source(spot.page, (spot.left + spot.right) / 2.0, (spot.bottom + spot.top) / 2.0);
            println!("edit back -> {back:?}");
        }
    }
}
