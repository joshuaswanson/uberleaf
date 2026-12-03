use std::path::PathBuf;
use std::sync::Arc;

use uberleaf_tex::runtime::{Runtime, Vfs};
use uberleaf_tex::texlive::TexLive;

fn usage() -> ! {
    eprintln!("usage: texrun tex|pdftex <workdir> <pool file> <terminal input>");
    std::process::exit(2);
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
        vfs.texlive = TexLive::discover().map(Arc::new);
    }
    let mut rt = Runtime::new(vfs, terminal_input.as_bytes());
    rt.echo_terminal = true;

    match args[1].as_str() {
        "tex" => uberleaf_tex::tex::Tex::new(rt).run(),
        "pdftex" => uberleaf_tex::pdftex::Tex::new(rt).run(),
        _ => usage(),
    }
}
