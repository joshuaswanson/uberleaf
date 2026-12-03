use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use uberleaf_tex::pdftex::Tex;
use uberleaf_tex::runtime::{Runtime, Vfs};
use uberleaf_tex::snapshot::SnapshotSink;
use uberleaf_tex::texlive::TexLive;

fn engine(workdir: &Path, pool: &[u8], texlive: &Option<Arc<TexLive>>, input: &str) -> Tex {
    let mut vfs = Vfs::default();
    vfs.search_dirs = vec![workdir.to_path_buf()];
    vfs.output_dir = Some(workdir.to_path_buf());
    vfs.files.insert("TEX.POOL".into(), Arc::new(pool.to_vec()));
    vfs.texlive = texlive.clone();
    Tex::new(Runtime::new(vfs, input.as_bytes()))
}

fn source_map(tex: &Tex) -> Vec<Vec<(String, u32, u32, u32, i32, i32, i32)>> {
    let index = tex.sync_index();
    let name = |file: u32| index.files[file as usize - 1].clone();
    let pages = index.pages.iter();
    pages.map(|runs| runs.iter().map(|r| (name(r.file), r.line, r.first_column, r.last_column, r.left, r.right, r.baseline)).collect()).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let workdir = PathBuf::from(&args[1]);
    let pool = std::fs::read(&args[2]).unwrap();
    let job = &args[3];
    let texlive = TexLive::discover().map(Arc::new);
    let input = format!("&pdflatex {job}\n");
    let source_name = format!("{job}.tex");
    let pdf = workdir.join(format!("{job}.pdf"));
    let source = std::fs::read(workdir.join(&source_name)).unwrap();

    let sink: SnapshotSink = Arc::new(Mutex::new(Vec::new()));
    let mut tex = engine(&workdir, &pool, &texlive, &input);
    tex.rt.ext.snapshots = Some(sink.clone());
    let start = Instant::now();
    tex.run();
    let full = start.elapsed();
    let reference = std::fs::read(&pdf).unwrap();
    let reference_map = source_map(&tex);
    let snapshots = std::mem::take(&mut *sink.lock().unwrap());
    eprintln!("full run with {} snapshots: {full:?}", snapshots.len());

    eprintln!("{:?}", snapshots[0].range_lengths());
    let t = Instant::now();
    for _ in 0..10 { std::hint::black_box(tex.clone()); }
    eprintln!("whole clone {:?}", t.elapsed() / 10);
    let t = Instant::now();
    for _ in 0..10 { std::hint::black_box(tex.snapshot(None)); }
    eprintln!("snapshot from scratch {:?}", t.elapsed() / 10);
    let last = tex.snapshot(None);
    let t = Instant::now();
    for _ in 0..10 { std::hint::black_box(tex.snapshot(Some(&last))); }
    eprintln!("snapshot sharing chunks {:?}", t.elapsed() / 10);
    let t = Instant::now();
    for _ in 0..10 { std::hint::black_box(tex.rt.clone()); }
    eprintln!("runtime clone {:?}", t.elapsed() / 10);
    let middle = &snapshots[snapshots.len() / 2];
    let start = Instant::now();
    tex.rt.ext.snapshots = None;
    tex.restore(middle);
    let restore = start.elapsed();
    let start = Instant::now();
    tex.resume();
    let resumed = std::fs::read(&pdf).unwrap();
    eprintln!(
        "resume after page {}: restore {restore:?}, rest of job {:?}, identical pdf: {}, identical source map: {}",
        middle.pages,
        start.elapsed(),
        resumed == reference,
        source_map(&tex) == reference_map
    );

    let edit_at = source.len() * 3 / 4;
    let edit_at = edit_at + source[edit_at..].iter().position(|&c| c == b' ').unwrap();
    let mut edited = source.clone();
    edited.splice(edit_at..edit_at, b" inserted words that change the layout".iter().copied());
    std::fs::write(workdir.join(&source_name), &edited).unwrap();
    let mut fresh = engine(&workdir, &pool, &texlive, &input);
    let start = Instant::now();
    fresh.run();
    let fresh_time = start.elapsed();
    let expected = std::fs::read(&pdf).unwrap();
    let expected_map = source_map(&fresh);

    let start = Instant::now();
    let usable = snapshots
        .iter()
        .rev()
        .find(|s| s.input_position(&source_name).is_some_and(|p| (p as usize) <= edit_at))
        .expect("no snapshot before the edit");
    tex.restore(usable);
    tex.rt.replace_input(&source_name, edited.clone());
    let restored = start.elapsed();
    let pages_before = tex.totalpages;
    let watch: SnapshotSink = Arc::new(Mutex::new(Vec::new()));
    tex.rt.ext.snapshots = Some(watch.clone());
    tex.resume();
    let incremental = start.elapsed();
    let first_new_page = watch.lock().unwrap().iter().find(|s| s.pages == pages_before + 1).map(|_| ());
    eprintln!("restore {restored:?}; next page ready, pages resumed: {}", first_new_page.is_some());
    let got = std::fs::read(&pdf).unwrap();
    std::fs::write(workdir.join(&source_name), &source).unwrap();
    eprintln!(
        "edit at byte {edit_at}: full rerun {fresh_time:?}, from page {} snapshot {incremental:?}, identical pdf: {}, identical source map: {}",
        usable.pages,
        got == expected,
        source_map(&tex) == expected_map
    );
}
