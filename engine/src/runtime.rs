use std::collections::HashMap;
use std::ops::{Index, IndexMut};
use std::path::PathBuf;
use std::sync::Arc;

use crate::texlive::{SearchKind, TexLive};


/// Unwinds to a program-level label of TeX's main body (`goto end_of_TEX`).
pub struct JumpOut(pub i32);

/// Unwinds out of a run that a newer edit has made pointless.
pub struct Cancelled;

pub fn rt_round(x: f64) -> i32 {
    x.round() as i32
}

/// A Pascal array with an arbitrary lower bound.
#[derive(Clone)]
pub struct PArr<T> {
    lo: i32,
    pub v: Vec<T>,
}

impl<T: Clone> PArr<T> {
    pub fn new(lo: i32, hi: i32, fill: T) -> Self {
        PArr { lo, v: vec![fill; (hi - lo + 1) as usize] }
    }
}

impl<T> Default for PArr<T> {
    fn default() -> Self {
        PArr { lo: 0, v: Vec::new() }
    }
}

impl<T: Clone> PArr<T> {
    /// The elements with Pascal indices `from..to`.
    pub fn slice(&self, from: i32, to: i32) -> &[T] {
        &self.v[(from - self.lo) as usize..(to - self.lo) as usize]
    }

    pub fn slice_mut(&mut self, from: i32, to: i32) -> &mut [T] {
        &mut self.v[(from - self.lo) as usize..(to - self.lo) as usize]
    }
}

impl PArr<u8> {
    pub fn to_bytes(&self) -> Vec<u8> {
        self.v.clone()
    }

    pub fn assign_str(&mut self, s: &[u8]) {
        for (i, slot) in self.v.iter_mut().enumerate() {
            *slot = s.get(i).copied().unwrap_or(b' ');
        }
    }
}

impl<T> Index<i32> for PArr<T> {
    type Output = T;
    #[inline]
    fn index(&self, i: i32) -> &T {
        &self.v[(i - self.lo) as usize]
    }
}

impl<T> IndexMut<i32> for PArr<T> {
    #[inline]
    fn index_mut(&mut self, i: i32) -> &mut T {
        &mut self.v[(i - self.lo) as usize]
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct FourQuarters {
    pub b0: i32,
    pub b1: i32,
    pub b2: i32,
    pub b3: i32,
}

impl<T: Clone + Default> Default for DArr<T> {
    fn default() -> Self {
        DArr::new(T::default())
    }
}

/// A web2c-style dynamically allocated array: indexed from 0, grows when
/// written past its end, and reads as the fill value beyond it.
#[derive(Clone)]
pub struct DArr<T> {
    fill: T,
    pub v: Vec<T>,
}

impl<T: Clone> DArr<T> {
    pub fn new(fill: T) -> Self {
        DArr { fill, v: Vec::new() }
    }

    pub fn ensure_len(&mut self, n: i32) {
        if self.v.len() < n as usize {
            self.v.resize(n as usize, self.fill.clone());
        }
    }
}

impl<T: Clone> Index<i32> for DArr<T> {
    type Output = T;
    #[inline]
    fn index(&self, i: i32) -> &T {
        self.v.get(i as usize).unwrap_or(&self.fill)
    }
}

impl<T: Clone> IndexMut<i32> for DArr<T> {
    #[inline]
    fn index_mut(&mut self, i: i32) -> &mut T {
        self.ensure_len(i + 1);
        &mut self.v[i as usize]
    }
}

/// TeX's `memory_word`: the variants overlay one 64-bit word exactly as
/// tex.web §113 requires (`b0`/`b1` share storage with `lh`, never `rh`).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct MemoryWord(pub u64);

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct TwoHalves(pub u64);

macro_rules! half_accessors {
    ($ty:ty) => {
        #[allow(dead_code)]
        impl $ty {
            #[inline] fn lo32(&self) -> u32 { self.0 as u32 }
            #[inline] fn hi32(&self) -> u32 { (self.0 >> 32) as u32 }
            #[inline] fn set_lo32(&mut self, v: u32) { self.0 = (self.0 & !0xffff_ffff) | v as u64; }
            #[inline] fn set_hi32(&mut self, v: u32) { self.0 = (self.0 & 0xffff_ffff) | ((v as u64) << 32); }
        }
    };
}
half_accessors!(MemoryWord);
half_accessors!(TwoHalves);

impl TwoHalves {
    #[inline] pub fn rh(&self) -> i32 { self.hi32() as i32 }
    #[inline] pub fn lh(&self) -> i32 { self.lo32() as i32 }
    #[inline] pub fn b0(&self) -> i32 { (self.lo32() & 0xffff) as i32 }
    #[inline] pub fn b1(&self) -> i32 { (self.lo32() >> 16) as i32 }
    #[inline] pub fn set_rh(&mut self, v: i32) { self.set_hi32(v as u32) }
    #[inline] pub fn set_lh(&mut self, v: i32) { self.set_lo32(v as u32) }
    #[inline] pub fn set_b0(&mut self, v: i32) { let lo = self.lo32(); self.set_lo32((lo & 0xffff_0000) | (v as u32 & 0xffff)) }
    #[inline] pub fn set_b1(&mut self, v: i32) { let lo = self.lo32(); self.set_lo32((lo & 0xffff) | ((v as u32 & 0xffff) << 16)) }
}

impl MemoryWord {
    #[inline] pub fn int(&self) -> i32 { self.lo32() as i32 }
    #[inline] pub fn set_int(&mut self, v: i32) { self.set_lo32(v as u32) }
    #[inline] pub fn gr(&self) -> f64 { f64::from_bits(self.0) }
    #[inline] pub fn set_gr(&mut self, v: f64) { self.0 = v.to_bits() }
    #[inline] pub fn hh(&self) -> TwoHalves { TwoHalves(self.0) }
    #[inline] pub fn set_hh(&mut self, v: TwoHalves) { self.0 = v.0 }
    #[inline] pub fn hh_rh(&self) -> i32 { self.hh().rh() }
    #[inline] pub fn hh_lh(&self) -> i32 { self.hh().lh() }
    #[inline] pub fn hh_b0(&self) -> i32 { self.hh().b0() }
    #[inline] pub fn hh_b1(&self) -> i32 { self.hh().b1() }
    #[inline] pub fn set_hh_rh(&mut self, v: i32) { self.set_hi32(v as u32) }
    #[inline] pub fn set_hh_lh(&mut self, v: i32) { self.set_lo32(v as u32) }
    #[inline] pub fn set_hh_b0(&mut self, v: i32) { let mut h = self.hh(); h.set_b0(v); self.0 = h.0 }
    #[inline] pub fn set_hh_b1(&mut self, v: i32) { let mut h = self.hh(); h.set_b1(v); self.0 = h.0 }
    #[inline] pub fn qqqq(&self) -> FourQuarters {
        FourQuarters { b0: self.qqqq_b0(), b1: self.qqqq_b1(), b2: self.qqqq_b2(), b3: self.qqqq_b3() }
    }
    #[inline] pub fn set_qqqq(&mut self, q: FourQuarters) {
        self.set_qqqq_b0(q.b0); self.set_qqqq_b1(q.b1); self.set_qqqq_b2(q.b2); self.set_qqqq_b3(q.b3);
    }
    #[inline] pub fn qqqq_b0(&self) -> i32 { (self.0 & 0xffff) as i32 }
    #[inline] pub fn qqqq_b1(&self) -> i32 { ((self.0 >> 16) & 0xffff) as i32 }
    #[inline] pub fn qqqq_b2(&self) -> i32 { ((self.0 >> 32) & 0xffff) as i32 }
    #[inline] pub fn qqqq_b3(&self) -> i32 { ((self.0 >> 48) & 0xffff) as i32 }
    #[inline] fn set_quarter(&mut self, shift: u32, v: i32) {
        self.0 = (self.0 & !(0xffffu64 << shift)) | (((v as u64) & 0xffff) << shift)
    }
    #[inline] pub fn set_qqqq_b0(&mut self, v: i32) { self.set_quarter(0, v) }
    #[inline] pub fn set_qqqq_b1(&mut self, v: i32) { self.set_quarter(16, v) }
    #[inline] pub fn set_qqqq_b2(&mut self, v: i32) { self.set_quarter(32, v) }
    #[inline] pub fn set_qqqq_b3(&mut self, v: i32) { self.set_quarter(48, v) }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FileKind {
    Alpha,
    Byte,
    Word,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Closed,
    Read,
    Write,
}

/// An output file's bytes. Full blocks are shared between clones of the
/// engine, so snapshots don't copy everything written so far.
#[derive(Clone, Default)]
pub struct OutBuf {
    blocks: Vec<Arc<Vec<u8>>>,
    tail: Vec<u8>,
}

const OUT_BLOCK: usize = 1 << 16;

impl OutBuf {
    pub fn len(&self) -> usize {
        self.blocks.len() * OUT_BLOCK + self.tail.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn extend_from_slice(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let n = (OUT_BLOCK - self.tail.len()).min(bytes.len());
            self.tail.extend_from_slice(&bytes[..n]);
            bytes = &bytes[n..];
            if self.tail.len() == OUT_BLOCK {
                self.blocks.push(Arc::new(std::mem::take(&mut self.tail)));
            }
        }
    }

    pub fn push(&mut self, b: u8) {
        self.extend_from_slice(&[b]);
    }

    pub fn clear(&mut self) {
        self.blocks.clear();
        self.tail.clear();
    }

    /// Overwrites already written bytes, as a writer that seeks back does.
    pub fn overwrite(&mut self, offset: usize, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            let at = offset + i;
            let (block, within) = (at / OUT_BLOCK, at % OUT_BLOCK);
            match self.blocks.get_mut(block) {
                Some(full) => Arc::make_mut(full)[within] = b,
                None => self.tail[within] = b,
            }
        }
    }

    pub fn into_vec(self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.len());
        for block in &self.blocks {
            v.extend_from_slice(block);
        }
        v.extend_from_slice(&self.tail);
        v
    }
}

#[derive(Clone)]
struct PFile {
    kind: FileKind,
    mode: Mode,
    name: String,
    terminal: bool,
    data: Arc<Vec<u8>>,
    pos: i64,
    out: OutBuf,
    word_buf: MemoryWord,
    byte_buf: i32,
    open_failed: bool,
}

/// Where TeX's files come from and go to. Editor buffers live in `files`,
/// so typesetting never needs to touch disk for them.
#[derive(Clone, Default)]
pub struct Vfs {
    pub files: HashMap<String, Arc<Vec<u8>>>,
    pub search_dirs: Vec<PathBuf>,
    pub area_dirs: HashMap<String, Vec<PathBuf>>,
    pub output_dir: Option<PathBuf>,
    pub texlive: Option<Arc<TexLive>>,
}

impl Vfs {
    /// An editor buffer by name. Project files are keyed by their plain relative
    /// path, while TeX asks for names like `./figs//plot.png`.
    fn buffer(&self, name: &str) -> Option<&Arc<Vec<u8>>> {
        if let Some(bytes) = self.files.get(name) {
            return Some(bytes);
        }
        self.files.get(&plain_path(name))
    }

    /// Finds a file the way `\\openin` does, with its modification time when on disk.
    pub fn find_input(&self, name: &str) -> Option<(Vec<u8>, Option<std::time::SystemTime>)> {
        if let Some(bytes) = self.buffer(name) {
            return Some((bytes.to_vec(), None));
        }
        let on_disk = |path: PathBuf| {
            let bytes = std::fs::read(&path).ok()?;
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            Some((bytes, modified))
        };
        let path = std::path::Path::new(name);
        if path.is_absolute() {
            return on_disk(path.to_path_buf());
        }
        for dir in &self.search_dirs {
            if let Some(found) = on_disk(dir.join(name)) {
                return Some(found);
            }
        }
        let texlive = self.texlive.as_ref()?;
        on_disk(texlive.find(name, SearchKind::Tex)?)
    }

    /// Finds a file by bare name in the editor buffers, the search directories
    /// and then the TeX Live subtrees for `kind`.
    pub fn read_kind(&self, name: &str, kind: SearchKind) -> Option<Vec<u8>> {
        if let Some(bytes) = self.buffer(name) {
            return Some(bytes.to_vec());
        }
        for dir in &self.search_dirs {
            if let Ok(bytes) = std::fs::read(dir.join(name)) {
                return Some(bytes);
            }
        }
        self.texlive.as_ref()?.read(name, kind)
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let (area, base) = match name.find(':') {
            Some(i) => (&name[..=i], &name[i + 1..]),
            None => ("", name),
        };
        let candidates = [base.to_string(), base.to_lowercase()];
        for candidate in &candidates {
            if let Some(bytes) = self.buffer(candidate) {
                return Some(bytes.to_vec());
            }
        }
        let dirs = self.area_dirs.get(area).unwrap_or(&self.search_dirs);
        for dir in dirs {
            for candidate in &candidates {
                if let Ok(bytes) = std::fs::read(dir.join(candidate)) {
                    return Some(bytes);
                }
            }
        }
        let kind = match area {
            "" | "TeXinputs:" => SearchKind::Tex,
            "TeXfonts:" => SearchKind::Tfm,
            _ => return None,
        };
        let texlive = self.texlive.as_ref()?;
        texlive.read(base, kind).or_else(|| {
            let bare = base.strip_suffix(".tex")?;
            texlive.read(bare, kind)
        })
    }

    fn write(&mut self, name: &str, bytes: Vec<u8>) {
        if let Some(dir) = &self.output_dir {
            let _ = std::fs::write(dir.join(name), &bytes);
        }
        self.files.insert(name.to_string(), Arc::new(bytes));
    }
}

#[derive(Clone, Default)]
pub struct Runtime {
    files: Vec<PFile>,
    pub vfs: Vfs,
    pub terminal_input: Vec<u8>,
    pub terminal_output: Vec<u8>,
    pub echo_terminal: bool,
    pub ext: crate::pdftex_ext::ExtState,
    opened: std::collections::HashSet<String>,
}

impl Runtime {
    pub fn new(vfs: Vfs, terminal_input: &[u8]) -> Self {
        Runtime { vfs, terminal_input: terminal_input.to_vec(), ..Default::default() }
    }

    pub fn new_file(&mut self, kind: FileKind) -> i32 {
        self.files.push(PFile {
            kind,
            mode: Mode::Closed,
            name: String::new(),
            terminal: false,
            data: Arc::default(),
            pos: 0,
            out: OutBuf::default(),
            word_buf: MemoryWord::default(),
            byte_buf: 0,
            open_failed: false,
        });
        (self.files.len() - 1) as i32
    }

    /// How far TeX has read into the open input file `name`.
    /// Whether the job has opened `name` for reading at any point so far.
    pub fn has_opened(&self, name: &str) -> bool {
        self.opened.contains(&plain_path(name))
    }

    /// The contents of the file open on handle `h` and how far into it the job has read.
    pub fn read_progress(&self, h: i32) -> (&[u8], i64) {
        let f = &self.files[h as usize];
        (&f.data, f.pos)
    }

    pub fn input_position(&self, name: &str) -> Option<i64> {
        self.files.iter().find(|f| f.mode == Mode::Read && f.name == name).map(|f| f.pos)
    }

    /// Replaces the contents of `name`, including any open handle on it. Text
    /// TeX has already read is assumed unchanged.
    pub fn replace_input(&mut self, name: &str, data: Vec<u8>) {
        let data = Arc::new(data);
        for f in self.files.iter_mut().filter(|f| f.mode == Mode::Read && f.name == name) {
            f.data = data.clone();
        }
        self.vfs.files.insert(name.to_string(), data);
    }

    /// The bytes written so far to an output file, for writers that seek back.
    pub fn output_bytes(&mut self, h: i32) -> &mut OutBuf {
        &mut self.files[h as usize].out
    }

    fn file(&mut self, h: i32) -> &mut PFile {
        &mut self.files[h as usize]
    }

    fn load_buffer(f: &mut PFile) {
        let p = f.pos;
        match f.kind {
            FileKind::Byte => {
                f.byte_buf = f.data.get(p as usize).copied().unwrap_or(0) as i32;
            }
            FileKind::Word => {
                let start = p as usize * 8;
                f.word_buf = match f.data.get(start..start + 8) {
                    Some(b) => MemoryWord(u64::from_le_bytes(b.try_into().unwrap())),
                    None => MemoryWord::default(),
                };
            }
            FileKind::Alpha => {}
        }
    }

    fn at_eof(f: &PFile) -> bool {
        match f.kind {
            FileKind::Word => f.pos as usize * 8 >= f.data.len(),
            _ => f.pos >= f.data.len() as i64,
        }
    }

    pub fn flush_terminal(&mut self) {
        if self.echo_terminal {
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(&self.terminal_output);
            let _ = out.flush();
            self.terminal_output.clear();
        }
    }
}

fn file_name(raw: &[u8]) -> String {
    let end = raw.iter().rposition(|&b| b != b' ').map_or(0, |i| i + 1);
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

macro_rules! impl_runtime {
    ($engine:ty) => {
impl $engine {
    pub fn rt_reset(&mut self, h: i32, name: &[u8], mode: &[u8]) {
        let name = file_name(name);
        let lazy = mode.windows(2).any(|w| w == b"/I");
        let terminal = name == "TTY:";
        let data = if terminal {
            Some(self.rt.terminal_input.clone())
        } else {
            self.rt.vfs.read(&name)
        };
        self.rt_reset_with(h, name, terminal, lazy, data);
    }

    /// Opens `h` for binary reading with contents found by the caller.
    pub fn rt_reset_found(&mut self, h: i32, name: String, data: Option<Vec<u8>>) {
        self.rt_reset_with(h, name, false, false, data);
    }

    fn rt_reset_with(&mut self, h: i32, name: String, terminal: bool, lazy: bool, data: Option<Vec<u8>>) {
        if data.is_some() {
            self.rt.opened.insert(plain_path(&name));
        }
        let f = self.rt.file(h);
        f.name = name;
        f.terminal = terminal;
        f.out.clear();
        match data {
            Some(data) => {
                f.data = Arc::new(data);
                f.mode = Mode::Read;
                f.open_failed = false;
                f.pos = if lazy { -1 } else { 0 };
                Runtime::load_buffer(f);
            }
            None => {
                f.data = Arc::default();
                f.mode = Mode::Closed;
                f.open_failed = true;
            }
        }
    }

    pub fn rt_rewrite(&mut self, h: i32, name: &[u8], _mode: &[u8]) {
        let name = file_name(name);
        let f = self.rt.file(h);
        f.terminal = name == "TTY:";
        f.name = name;
        f.out.clear();
        f.mode = Mode::Write;
        f.open_failed = false;
    }

    pub fn rt_erstat(&mut self, h: i32) -> i32 {
        self.rt.file(h).open_failed as i32
    }

    pub fn rt_close(&mut self, h: i32) {
        let f = self.rt.file(h);
        let was_writing = f.mode == Mode::Write && !f.terminal;
        f.mode = Mode::Closed;
        f.data = Arc::default();
        if was_writing {
            let name = f.name.clone();
            let bytes = std::mem::take(&mut f.out).into_vec();
            self.rt.vfs.write(&name, bytes);
        }
    }

    pub fn rt_get(&mut self, h: i32) {
        let f = self.rt.file(h);
        f.pos += 1;
        Runtime::load_buffer(f);
    }

    pub fn rt_put(&mut self, h: i32) {
        let f = self.rt.file(h);
        match f.kind {
            FileKind::Word => {
                let bytes = f.word_buf.0.to_le_bytes();
                f.out.extend_from_slice(&bytes);
            }
            FileKind::Byte => {
                let b = f.byte_buf as u8;
                f.out.push(b);
            }
            FileKind::Alpha => panic!("put on a text file"),
        }
    }

    pub fn rt_eof(&mut self, h: i32) -> bool {
        let f = self.rt.file(h);
        f.mode != Mode::Read || Runtime::at_eof(f)
    }

    pub fn rt_eoln(&mut self, h: i32) -> bool {
        let f = self.rt.file(h);
        Runtime::at_eof(f) || f.data.get(f.pos as usize) == Some(&b'\n')
    }

    pub fn rt_fbuf_alpha(&mut self, h: i32) -> i32 {
        let f = self.rt.file(h);
        match f.data.get(f.pos as usize) {
            Some(&b'\n') | None => b' ' as i32,
            Some(&c) => c as i32,
        }
    }

    pub fn rt_fbuf_byte(&mut self, h: i32) -> i32 {
        self.rt.file(h).byte_buf
    }

    pub fn rt_set_fbuf_byte(&mut self, h: i32, v: i32) {
        self.rt.file(h).byte_buf = v;
    }

    pub fn rt_fbuf_word(&mut self, h: i32) -> MemoryWord {
        self.rt.file(h).word_buf
    }

    pub fn rt_fbuf_word_mut(&mut self, h: i32) -> &mut MemoryWord {
        &mut self.rt.file(h).word_buf
    }

    pub fn rt_set_fbuf_word(&mut self, h: i32, v: MemoryWord) {
        self.rt.file(h).word_buf = v;
    }

    pub fn rt_read_char(&mut self, h: i32) -> i32 {
        let c = self.rt_fbuf_alpha(h);
        self.rt_get(h);
        c
    }

    pub fn rt_readln(&mut self, h: i32) {
        while !self.rt_eoln(h) {
            self.rt_get(h);
        }
        self.rt_get(h);
    }

    fn emit(&mut self, h: i32, bytes: &[u8]) {
        let f = self.rt.file(h);
        if f.terminal {
            self.rt.terminal_output.extend_from_slice(bytes);
        } else {
            f.out.extend_from_slice(bytes);
        }
    }

    pub fn rt_write_str(&mut self, h: i32, s: &[u8]) {
        self.emit(h, s);
    }

    pub fn rt_write_char(&mut self, h: i32, c: i32) {
        self.emit(h, &[c as u8]);
    }

    pub fn rt_write_int(&mut self, h: i32, v: i32, width: i32) {
        let s = format!("{:>width$}", v, width = width.max(0) as usize);
        self.emit(h, s.as_bytes());
    }

    pub fn rt_write_byte(&mut self, h: i32, b: i32) {
        self.emit(h, &[b as u8]);
    }

    pub fn rt_writeln(&mut self, h: i32) {
        self.emit(h, b"\n");
    }

    pub fn rt_break(&mut self, _h: i32) {
        self.rt.flush_terminal();
    }

    pub fn rt_breakin(&mut self, _h: i32) {}

    pub fn rt_getc(&mut self, h: i32) -> i32 {
        let f = self.rt.file(h);
        match f.data.get(f.pos as usize) {
            Some(&b) => {
                f.pos += 1;
                Runtime::load_buffer(f);
                b as i32
            }
            None => -1,
        }
    }

    pub fn rt_seconds_and_micros(&mut self) -> (i32, i32) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        (now.as_secs() as i32, now.subsec_micros() as i32)
    }

    /// Runs TeX's main program to completion, honouring non-local jumps.
    pub fn run(&mut self) {
        $crate::runtime::install_quiet_jump_hook();
        let mut entry = 0;
        loop {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.main_body(entry)));
            match result {
                Ok(()) => break,
                Err(payload) => match payload.downcast_ref::<JumpOut>() {
                    Some(jump) => entry = <$engine>::label_entry(jump.0),
                    None => std::panic::resume_unwind(payload),
                },
            }
        }
        self.rt.flush_terminal();
    }
}

    };
}

impl_runtime!(crate::tex::Tex);
impl_runtime!(crate::pdftex::Tex);

pub fn install_quiet_jump_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info.payload();
            if payload.downcast_ref::<JumpOut>().is_none() && payload.downcast_ref::<Cancelled>().is_none() {
                default(info);
            }
        }));
    });
}

/// A project path as the editor keys it, from a name TeX asked for like `./figs//plot.png`.
fn plain_path(name: &str) -> String {
    name.split('/').filter(|p| !p.is_empty() && *p != ".").collect::<Vec<_>>().join("/")
}
