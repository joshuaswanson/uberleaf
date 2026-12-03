use std::path::PathBuf;
use std::sync::Arc;

use uberleaf_tex::runtime::{Runtime, Vfs};
use uberleaf_tex::texlive::TexLive;

fn usage() -> ! {
    eprintln!("usage: texrun tex|pdftex <workdir> <pool file> <terminal input>");
    std::process::exit(2);
}

/// With `UBERLEAF_CACHE` set, missing files are downloaded into it;
/// `UBERLEAF_NO_LOCAL_TEXLIVE` hides the installed TeX Live.
#[cfg(feature = "fetch")]
fn texlive() -> Option<Arc<TexLive>> {
    let Some(cache) = std::env::var_os("UBERLEAF_CACHE") else { return TexLive::discover().map(Arc::new) };
    let use_local = std::env::var_os("UBERLEAF_NO_LOCAL_TEXLIVE").is_none();
    let listener: uberleaf_tex::packages::FetchListener = Arc::new(|event| eprintln!("[packages] {event:?}"));
    let texlive = TexLive::with_downloads(PathBuf::from(cache), use_local, listener);
    if std::env::var_os("UBERLEAF_PREFETCH").is_some() {
        texlive.prefetch_format();
    }
    Some(Arc::new(texlive))
}

#[cfg(not(feature = "fetch"))]
fn texlive() -> Option<Arc<TexLive>> {
    TexLive::discover().map(Arc::new)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        usage();
    }
    let workdir = PathBuf::from(&args[2]);
    let pool = std::fs::read(&args[3]).expect("cannot read pool file");
    let terminal_input = args[4].replace("\\n", "\n");

    let mut vfs = Vfs::default();
    vfs.search_dirs = vec![workdir.clone()];
    vfs.output_dir = Some(workdir);
    vfs.files.insert("TEX.POOL".into(), Arc::new(pool));
    if args[1] == "pdftex" {
        vfs.texlive = texlive();
    }
    let mut rt = Runtime::new(vfs, terminal_input.as_bytes());
    rt.echo_terminal = true;

    match args[1].as_str() {
        "tex" => uberleaf_tex::tex::Tex::new(rt).run(),
        "pdftex" => uberleaf_tex::pdftex::Tex::new(rt).run(),
        _ => usage(),
    }
}
