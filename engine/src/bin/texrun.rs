use std::path::PathBuf;

use uberleaf_tex::runtime::{Runtime, Vfs};
use uberleaf_tex::tex::Tex;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: texrun <workdir> <terminal input>");
        std::process::exit(2);
    }
    let workdir = PathBuf::from(&args[1]);
    let terminal_input = args[2].replace("\\n", "\n");
    let mut vfs = Vfs::default();
    vfs.search_dirs = vec![workdir.clone()];
    vfs.output_dir = Some(workdir);
    let mut rt = Runtime::new(vfs, terminal_input.as_bytes());
    rt.echo_terminal = true;
    let mut tex = Tex::new(rt);
    tex.run();
}
