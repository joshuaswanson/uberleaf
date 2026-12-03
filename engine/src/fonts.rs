//! pdfTeX's font map handling and font resource output, ported from TeX Live's
//! pdftexdir/mapfile.c, writefont.c, writeenc.c and tounicode.c.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use crate::pdftex::Tex;
use crate::pdftex_ext::{UNI_STRING, UNI_UNDEF};
use crate::t1subset;
use crate::texlive::SearchKind;

const NONTFM: &str = "<nontfm>";
const NOTDEF: &str = ".notdef";
const FD_FLAGS_DEFAULT_EMBED: i32 = 4;
const FD_FLAGS_DEFAULT_NON_EMBED: i32 = 0x22;
const UNI_EXTRA_STRING: i32 = -3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FontKind {
    Type1,
    TrueType,
    OpenType,
    Pk,
}

#[derive(Clone, Debug)]
pub struct FmEntry {
    pub tfm_name: String,
    pub ps_name: Option<String>,
    pub ff_name: Option<String>,
    pub encname: Option<String>,
    pub fd_flags: Option<i32>,
    pub slant: i32,
    pub extend: i32,
    pub kind: FontKind,
    pub included: bool,
    pub subsetted: bool,
    pub std_t1font: Option<usize>,
    pid: i32,
}

impl FmEntry {
    fn is_reencoded(&self) -> bool {
        self.encname.is_some()
    }
    fn is_builtin(&self) -> bool {
        self.ff_name.is_none()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum UpdateMode {
    DupIgnore,
    Replace,
    Delete,
}

/// The font map database. It is shared between snapshots and only copied
/// when a `\pdfmapfile`/`\pdfmapline` changes it.
#[derive(Clone, Default)]
pub struct FontMaps {
    pending: Option<(String, UpdateMode)>,
    loaded: bool,
    by_tfm: Arc<HashMap<String, Arc<FmEntry>>>,
    in_use: HashSet<String>,
}

#[derive(Clone)]
struct EncodingEntry {
    glyph_names: Arc<Vec<String>>,
    objnum: i32,
    used: BTreeSet<u8>,
}

#[derive(Clone, Copy, Default)]
struct Dim {
    val: i32,
    set: bool,
}

const ASCENT: usize = 0;
const CAPHEIGHT: usize = 1;
const DESCENT: usize = 2;
const ITALIC_ANGLE: usize = 3;
const STEMV: usize = 4;
const XHEIGHT: usize = 5;
const FONTBBOX1: usize = 6;
const FONTBBOX2: usize = 7;
const FONTBBOX3: usize = 8;
const FONTBBOX4: usize = 9;
const GEN_KEY_NUM: usize = 6;
const DIM_NAMES: [&str; GEN_KEY_NUM] = ["Ascent", "CapHeight", "Descent", "ItalicAngle", "StemV", "XHeight"];

#[derive(Clone)]
struct FontDescriptor {
    fm: Arc<FmEntry>,
    objnum: i32,
    fontname: String,
    subset_tag: Option<String>,
    ff_found: bool,
    ff_objnum: i32,
    dims: [Dim; 10],
    builtin_glyph_names: Option<Vec<Option<String>>>,
    used_chars: BTreeSet<u8>,
    glyphs: BTreeSet<String>,
}

#[derive(Clone)]
struct FontDictionary {
    fm: Arc<FmEntry>,
    objnum: i32,
    tex_font: i32,
    descriptor: usize,
    encoding: Option<String>,
    first_char: i32,
    last_char: i32,
    widths_objnum: i32,
}

/// Fonts used so far in the PDF being written.
#[derive(Clone, Default)]
pub struct FontOutput {
    descriptors: Vec<FontDescriptor>,
    descriptor_by_file: BTreeMap<(String, i32, i32), usize>,
    dictionaries: BTreeMap<String, FontDictionary>,
    encodings: BTreeMap<String, EncodingEntry>,
    subset_tags: HashSet<String>,
}

/// Index in `Tex::pdffontmap` meaning "looked up, no map entry".
const NO_ENTRY: i32 = -1;

fn starts_with_digit(s: &[u8]) -> bool {
    s.first().is_some_and(u8::is_ascii_digit)
}

fn check_std_t1font(name: &str) -> Option<usize> {
    const NAMES: [&str; 14] = [
        "Courier", "Courier-Bold", "Courier-Oblique", "Courier-BoldOblique", "Helvetica", "Helvetica-Bold",
        "Helvetica-Oblique", "Helvetica-BoldOblique", "Symbol", "Times-Roman", "Times-Bold", "Times-Italic",
        "Times-BoldItalic", "ZapfDingbats",
    ];
    NAMES.iter().position(|&n| n == name)
}

fn has_suffix_ignore_case(name: &str, suffix: &str) -> bool {
    name.len() > suffix.len() && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// Parses one map line into an entry, with the warnings pdfTeX would print.
fn scan_map_line(line: &[u8], warnings: &mut Vec<String>) -> Option<FmEntry> {
    let mut r = line;
    if r.is_empty() || matches!(r[0], b' ' | b'%' | b'#' | b';' | b'*' | b'\r' | b'\n') {
        return None;
    }
    let skip_spaces = |r: &mut &[u8]| {
        while r.first() == Some(&b' ') {
            *r = &r[1..];
        }
    };
    let read_field = |r: &mut &[u8]| -> String {
        let end = r.iter().position(|&c| matches!(c, b' ' | b'<' | b'"')).unwrap_or(r.len());
        let field = String::from_utf8_lossy(&r[..end]).into_owned();
        *r = &r[end..];
        skip_spaces(r);
        field
    };
    let mut fm = FmEntry {
        tfm_name: String::new(),
        ps_name: None,
        ff_name: None,
        encname: None,
        fd_flags: None,
        slant: 0,
        extend: 0,
        kind: FontKind::Type1,
        included: false,
        subsetted: false,
        std_t1font: None,
        pid: -1,
    };
    fm.tfm_name = read_field(&mut r);
    'fields: {
        if r.is_empty() {
            break 'fields;
        }
        if !starts_with_digit(r) {
            let ps = read_field(&mut r);
            if !ps.is_empty() {
                fm.ps_name = Some(ps);
            }
            if r.is_empty() {
                break 'fields;
            }
        }
        if starts_with_digit(r) {
            let digits = r.iter().take_while(|c| c.is_ascii_digit()).count();
            if matches!(r.get(digits), None | Some(b' ' | b'"' | b'<')) {
                fm.fd_flags = std::str::from_utf8(&r[..digits]).unwrap().parse().ok();
                r = &r[digits..];
            }
        }
        let (mut u, mut v) = (0u8, 0u8);
        loop {
            skip_spaces(&mut r);
            match r.first() {
                None => break,
                Some(b'"') => {
                    r = &r[1..];
                    u = 0;
                    v = 0;
                    loop {
                        skip_spaces(&mut r);
                        let text = String::from_utf8_lossy(r);
                        let number_len = text
                            .char_indices()
                            .take_while(|&(i, c)| c.is_ascii_digit() || c == '.' || (i == 0 && (c == '-' || c == '+')))
                            .count();
                        let number = text[..number_len].parse::<f64>().ok();
                        if let Some(d) = number {
                            let mut s = &r[number_len..];
                            while s.first().is_some_and(u8::is_ascii_whitespace) {
                                s = &s[1..];
                            }
                            let d = d as f32 * 1000.0;
                            let rounded = (if d > 0.0 { d + 0.5 } else { d - 0.5 }) as i32;
                            if s.starts_with(b"SlantFont") {
                                fm.slant = rounded;
                                r = &s[9..];
                            } else if s.starts_with(b"ExtendFont") {
                                fm.extend = if rounded == 1000 { 0 } else { rounded };
                                r = &s[10..];
                            } else {
                                let end = s.iter().position(|&c| matches!(c, b' ' | b'"')).unwrap_or(s.len());
                                warnings.push(format!(
                                    "invalid entry for `{}': unknown name `{}' ignored",
                                    fm.tfm_name,
                                    String::from_utf8_lossy(&s[..end])
                                ));
                                r = &s[end..];
                            }
                        } else {
                            let end = r.iter().position(|&c| matches!(c, b' ' | b'"')).unwrap_or(r.len());
                            r = &r[end..];
                        }
                        if r.first() != Some(&b' ') {
                            break;
                        }
                    }
                    if r.first() == Some(&b'"') {
                        r = &r[1..];
                    } else {
                        warnings.push(format!("invalid entry for `{}': closing quote missing", fm.tfm_name));
                        return None;
                    }
                }
                Some(_) => {
                    if r.starts_with(b"PidEid=") {
                        let text = String::from_utf8_lossy(&r[7..]).into_owned();
                        let mut parts = text.splitn(2, ',');
                        let a = parts.next().and_then(|p| p.trim().parse::<i32>().ok());
                        let rest = parts.next().unwrap_or("").trim_start();
                        let b_len = rest.chars().take_while(|c| c.is_ascii_digit()).count();
                        if let (Some(a), Ok(_)) = (a, rest[..b_len].parse::<i32>()) {
                            fm.pid = a;
                            let consumed = text.len() - rest.len() + b_len;
                            r = &r[7 + consumed..];
                            continue;
                        }
                    }
                    let (mut a, mut b) = (0u8, 0u8);
                    if r[0] == b'<' {
                        a = b'<';
                        r = &r[1..];
                        if matches!(r.first(), Some(b'<' | b'[')) {
                            b = r[0];
                            r = &r[1..];
                        }
                    }
                    let field = read_field(&mut r);
                    if has_suffix_ignore_case(&field, ".enc") && field.len() > 4 {
                        fm.encname = Some(field);
                        u = 0;
                        v = 0;
                    } else if !field.is_empty() {
                        if a == b'<' || u == b'<' {
                            fm.included = true;
                            if (a == b'<' && b == 0) || (a == 0 && v == 0) {
                                fm.subsetted = true;
                            }
                        }
                        fm.ff_name = Some(field);
                        u = 0;
                        v = 0;
                        if r.is_empty() {
                            break 'fields;
                        }
                    } else {
                        u = a;
                        v = b;
                    }
                }
            }
        }
    }
    if let Some(ps) = &fm.ps_name {
        fm.std_t1font = check_std_t1font(ps);
    }
    fm.kind = match &fm.ff_name {
        Some(ff) if ff.len() > 3 => {
            if has_suffix_ignore_case(ff, ".ttf") || has_suffix_ignore_case(ff, ".ttc") {
                FontKind::TrueType
            } else if has_suffix_ignore_case(ff, ".otf") {
                FontKind::OpenType
            } else {
                FontKind::Type1
            }
        }
        _ if fm.ps_name.is_none() => FontKind::Pk,
        _ => FontKind::Type1,
    };
    check_map_entry(&mut fm, warnings).then_some(fm)
}

fn check_map_entry(fm: &mut FmEntry, warnings: &mut Vec<String>) -> bool {
    let mut ok = true;
    if fm.ff_name.is_some() && !fm.included {
        warnings.push(format!(
            "ambiguous entry for `{}': font file present but not included, will be treated as font file not present",
            fm.tfm_name
        ));
        fm.ff_name = None;
    }
    let name = fm.tfm_name.clone();
    let mut fail = |msg: String| {
        warnings.push(msg);
        ok = false;
    };
    if name.is_empty() {
        fail("invalid map entry: tfm missing".into());
    }
    if fm.kind == FontKind::TrueType && fm.is_reencoded() && !fm.subsetted {
        fail(format!("invalid entry for `{name}': only subsetted TrueType fonts can be reencoded"));
    }
    let embedded_t1 = fm.kind == FontKind::Type1 && fm.included;
    if (fm.slant != 0 || fm.extend != 0) && (name.is_empty() || !embedded_t1) {
        fail(format!("invalid entry for `{name}': SlantFont/ExtendFont can be used only with embedded Type1 fonts"));
    }
    if fm.slant.abs() > 1000 {
        fail(format!("invalid entry for `{name}': SlantFont value too big: {}", fm.slant as f64 / 1000.0));
    }
    if fm.extend.abs() > 2000 {
        fail(format!("invalid entry for `{name}': ExtendFont value too big: {}", fm.extend as f64 / 1000.0));
    }
    if fm.pid != -1 && !(fm.kind == FontKind::TrueType && fm.subsetted && !fm.is_reencoded()) {
        fail(format!(
            "invalid entry for `{name}': PidEid can be used only with subsetted non-reencoded TrueType fonts"
        ));
    }
    ok
}

impl FontMaps {
    pub fn init(&mut self, name: &str) {
        if self.pending.is_none() && !self.loaded {
            self.pending = Some((name.to_string(), UpdateMode::DupIgnore));
        }
    }

    fn insert(&mut self, fm: FmEntry, mode: UpdateMode, suppress_dup_warning: bool, warnings: &mut Vec<String>) {
        if fm.tfm_name == NONTFM {
            return;
        }
        if self.by_tfm.contains_key(&fm.tfm_name) {
            match mode {
                UpdateMode::DupIgnore => {
                    if !suppress_dup_warning {
                        warnings.push(format!(
                            "fontmap entry for `{}' already exists, duplicates ignored",
                            fm.tfm_name
                        ));
                    }
                    return;
                }
                UpdateMode::Replace | UpdateMode::Delete => {
                    if self.in_use.contains(&fm.tfm_name) {
                        warnings.push(format!(
                            "fontmap entry for `{}' has been used, replace/delete not allowed",
                            fm.tfm_name
                        ));
                        return;
                    }
                    Arc::make_mut(&mut self.by_tfm).remove(&fm.tfm_name);
                }
            }
        }
        if mode != UpdateMode::Delete {
            Arc::make_mut(&mut self.by_tfm).insert(fm.tfm_name.clone(), Arc::new(fm));
        }
    }
}

fn parse_map_item(s: &[u8]) -> (UpdateMode, bool, &[u8]) {
    let mut s = s.strip_prefix(b" ").unwrap_or(s);
    let (mode, flush_default) = match s.first() {
        Some(b'+') => (UpdateMode::DupIgnore, false),
        Some(b'=') => (UpdateMode::Replace, false),
        Some(b'-') => (UpdateMode::Delete, false),
        _ => (UpdateMode::DupIgnore, true),
    };
    if !flush_default {
        s = &s[1..];
    }
    let s = s.strip_prefix(b" ").unwrap_or(s);
    (mode, flush_default, s)
}

fn utf16be(code: i32) -> String {
    if code <= 0xFFFF {
        format!("{code:04X}")
    } else {
        let v = code - 0x10000;
        format!("{:04X}{:04X}", v / 0x400 + 0xD800, v % 0x400 + 0xDC00)
    }
}

fn check_unicode_value(s: &str, multiple: bool) -> Option<i32> {
    let l = s.len();
    if l == 0 || (multiple && l % 4 != 0) || (!multiple && !(4..=6).contains(&l)) {
        return None;
    }
    if !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    if multiple {
        let mut code = 0;
        for chunk in s.as_bytes().chunks(4) {
            code = i32::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).ok()?;
            if !((0..=0xD7FF).contains(&code) || (0xE000..=0xFFFF).contains(&code)) {
                return None;
            }
        }
        Some(code)
    } else {
        let code = i32::from_str_radix(s, 16).ok()?;
        ((0..=0xD7FF).contains(&code) || (0xE000..=0x10FFFF).contains(&code)).then_some(code)
    }
}

impl Tex {
    fn print_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.printchar(b as i32);
        }
    }

    fn pdf_printf(&mut self, text: &str) {
        self.pdf_out_bytes(text.as_bytes());
    }

    fn warn_all(&mut self, warnings: Vec<String>) {
        for w in warnings {
            self.pdftex_warn(&w);
        }
    }

    fn find_font_file(&self, name: &str, kind: SearchKind) -> Option<(String, Vec<u8>)> {
        let vfs = &self.rt.vfs;
        if let Some(bytes) = vfs.files.get(name) {
            return Some((name.to_string(), bytes.to_vec()));
        }
        for dir in &vfs.search_dirs {
            let path = dir.join(name);
            if let Ok(bytes) = std::fs::read(&path) {
                return Some((path.to_string_lossy().into_owned(), bytes));
            }
        }
        let path = vfs.texlive.as_ref()?.find(name, kind)?;
        Some((path.to_string_lossy().into_owned(), std::fs::read(path).ok()?))
    }

    fn read_map_file(&mut self, name: &str, mode: UpdateMode) {
        let Some((path, bytes)) = self.find_font_file(name, SearchKind::Map) else {
            self.pdftex_warn("cannot open font map file");
            return;
        };
        self.print_bytes(format!("{{{path}").as_bytes());
        let suppress = self.getpdfsuppresswarningdupmap() > 0;
        let mut warnings = Vec::new();
        let maps = &mut self.rt.ext.fonts.maps;
        for line in bytes.split(|&c| c == b'\n') {
            if let Some(fm) = scan_map_line(line, &mut warnings) {
                maps.insert(fm, mode, suppress, &mut warnings);
            }
        }
        self.warn_all(warnings);
        self.print_bytes(b"}");
    }

    fn read_map_line(&mut self, line: &[u8], mode: UpdateMode) {
        let suppress = self.getpdfsuppresswarningdupmap() > 0;
        let mut warnings = Vec::new();
        if let Some(fm) = scan_map_line(line, &mut warnings) {
            self.rt.ext.fonts.maps.insert(fm, mode, suppress, &mut warnings);
        }
        self.warn_all(warnings);
    }

    fn load_pending_map(&mut self) {
        self.rt.ext.fonts.maps.loaded = true;
        if let Some((name, mode)) = self.rt.ext.fonts.maps.pending.take() {
            self.read_map_file(&name, mode);
        }
    }

    pub(crate) fn process_map_item(&mut self, item: &[u8], is_file: bool) {
        let (mode, flush_default, s) = parse_map_item(item);
        if flush_default {
            self.rt.ext.fonts.maps.pending = None;
        }
        self.load_pending_map();
        if is_file {
            let end = s.iter().position(|&c| c == b' ').unwrap_or(s.len());
            if end > 0 {
                let name = String::from_utf8_lossy(&s[..end]).into_owned();
                self.read_map_file(&name, mode);
            }
        } else if !s.is_empty() {
            self.read_map_line(s, mode);
        }
    }

    fn map_entry(&self, f: i32) -> Option<Arc<FmEntry>> {
        let k = self.pdffontmap[f];
        (k > 0).then(|| self.rt.ext.fonts.map_entries[(k - 1) as usize].clone())
    }

    pub(crate) fn has_fm_entry(&mut self, f: i32) -> bool {
        if self.pdffontmap[f] == 0 {
            if !self.rt.ext.fonts.maps.loaded {
                self.load_pending_map();
            }
            let tfm = String::from_utf8_lossy(&self.tex_string(self.fontname[f])).into_owned();
            let fonts = &mut self.rt.ext.fonts;
            self.pdffontmap[f] = match (fonts.entry_numbers.get(&tfm), fonts.maps.by_tfm.get(&tfm)) {
                (Some(&number), _) => number,
                (None, Some(fm)) => {
                    fonts.map_entries.push(fm.clone());
                    let number = fonts.map_entries.len() as i32;
                    fonts.entry_numbers.insert(tfm.clone(), number);
                    fonts.maps.in_use.insert(tfm);
                    number
                }
                (None, None) => NO_ENTRY,
            };
        }
        self.pdffontmap[f] != NO_ENTRY
    }

    pub(crate) fn is_scalable(&mut self, f: i32) -> bool {
        self.has_fm_entry(f) && self.map_entry(f).unwrap().kind != FontKind::Pk
    }

    pub(crate) fn has_space_char(&mut self, f: i32) -> bool {
        if !self.is_scalable(f) {
            return false;
        }
        let fm = self.map_entry(f).unwrap();
        match &fm.encname {
            Some(enc) => self.encoding(enc).is_some_and(|names| names[32] == "space"),
            None => false,
        }
    }

    fn encoding(&mut self, name: &str) -> Option<Arc<Vec<String>>> {
        if let Some(e) = self.rt.ext.fonts.output.encodings.get(name) {
            return Some(e.glyph_names.clone());
        }
        let Some((path, bytes)) = self.find_font_file(name, SearchKind::Enc) else {
            panic!("pdfTeX error: cannot open encoding file for reading: {name}");
        };
        self.print_bytes(format!("{{{path}").as_bytes());
        let names = t1subset::load_enc_file(&bytes, name).unwrap_or_else(|e| panic!("pdfTeX error: {e}"));
        self.print_bytes(b"}");
        let names = Arc::new(names);
        self.rt.ext.fonts.output.encodings.insert(
            name.to_string(),
            EncodingEntry { glyph_names: names.clone(), objnum: 0, used: BTreeSet::new() },
        );
        Some(names)
    }

    fn char_range(&mut self, f: i32) -> (i32, i32) {
        let (bc, ec) = (self.fontbc[f] as i32, self.fontec[f] as i32);
        let first = (bc..=ec).find(|&c| self.ext_pdfcharmarked(f, c));
        let last = (bc..=ec).rev().find(|&c| self.ext_pdfcharmarked(f, c));
        match (first, last) {
            (Some(a), Some(b)) if a <= b => (a, b),
            _ => (1, 0),
        }
    }

    fn marked_chars(&mut self, f: i32, first: i32, last: i32) -> BTreeSet<u8> {
        (first..=last).filter(|&c| self.ext_pdfcharmarked(f, c)).map(|c| c as u8).collect()
    }

    fn preset_dims(&mut self, f: i32) -> [Dim; 10] {
        let size = self.pdffontsize[f];
        let mut d = [Dim::default(); 10];
        let slant = self.getslant(f) as f64 / 65536.0;
        let angle = (-slant.atan() * (180.0 / std::f64::consts::PI)) as i32;
        d[ITALIC_ANGLE].val = self.dividescaled(angle, size, 3);
        let h = self.getcharheight(f, b'h' as i32);
        d[ASCENT].val = self.dividescaled(h, size, 3);
        let cap = self.getcharheight(f, b'H' as i32);
        d[CAPHEIGHT].val = self.dividescaled(cap, size, 3);
        let y = self.getchardepth(f, b'y' as i32);
        let descent = -self.dividescaled(y, size, 3);
        d[DESCENT].val = descent.min(0);
        let dot = self.getcharwidth(f, b'.' as i32) / 3;
        d[STEMV].val = self.dividescaled(dot, size, 3);
        let x = self.getxheight(f);
        d[XHEIGHT].val = self.dividescaled(x, size, 3);
        d[FONTBBOX1].val = 0;
        d[FONTBBOX2].val = d[DESCENT].val;
        let quad = self.getquad(f);
        d[FONTBBOX3].val = self.dividescaled(quad, size, 3);
        d[FONTBBOX4].val = d[CAPHEIGHT].val.max(d[ASCENT].val);
        for dim in &mut d {
            dim.set = true;
        }
        d
    }

    fn new_descriptor(&mut self, fm: &Arc<FmEntry>, f: i32) -> usize {
        let dims = self.preset_dims(f);
        let fontname = fm.ps_name.clone().unwrap_or_else(|| fm.tfm_name.clone());
        let out = &mut self.rt.ext.fonts.output;
        out.descriptors.push(FontDescriptor {
            fm: fm.clone(),
            objnum: 0,
            fontname,
            subset_tag: None,
            ff_found: false,
            ff_objnum: 0,
            dims,
            builtin_glyph_names: None,
            used_chars: BTreeSet::new(),
            glyphs: BTreeSet::new(),
        });
        out.descriptors.len() - 1
    }

    fn write_widths(&mut self, f: i32, first: i32, last: i32) -> i32 {
        let objnum = self.pdfnewobjnum();
        self.pdfbeginobj(objnum, 1);
        let size = self.pdffontsize[f];
        let mut text = String::from("[");
        for c in first..=last {
            let w = self.getcharwidth(f, c);
            let w = self.dividescaled(w, size, 4);
            text.push_str(&(w / 10).to_string());
            if w % 10 != 0 {
                text.push_str(&format!(".{}", w % 10));
            }
            if c != last {
                text.push(' ');
            }
        }
        text.push_str("]\n");
        self.pdf_printf(&text);
        self.pdfendobj();
        objnum
    }

    fn create_font_dictionary(&mut self, fm: Arc<FmEntry>, objnum: i32, f: i32) {
        let (first, last) = self.char_range(f);
        let used = self.marked_chars(f, first, last);
        let mut encoding = None;
        if let Some(enc) = &fm.encname {
            if self.encoding(enc).is_some() && matches!(fm.kind, FontKind::Type1 | FontKind::OpenType) {
                if self.rt.ext.fonts.output.encodings[enc].objnum == 0 {
                    let n = self.pdfnewobjnum();
                    self.rt.ext.fonts.output.encodings.get_mut(enc).unwrap().objnum = n;
                }
                self.rt.ext.fonts.output.encodings.get_mut(enc).unwrap().used.extend(&used);
                encoding = Some(enc.clone());
            }
        }
        let descriptor;
        if !fm.is_builtin() {
            if fm.kind == FontKind::Type1 {
                let key = (fm.ff_name.clone().unwrap(), fm.slant, fm.extend);
                descriptor = match self.rt.ext.fonts.output.descriptor_by_file.get(&key) {
                    Some(&d) => d,
                    None => {
                        let d = self.new_descriptor(&fm, f);
                        self.rt.ext.fonts.output.descriptor_by_file.insert(key, d);
                        d
                    }
                };
            } else {
                descriptor = self.new_descriptor(&fm, f);
            }
            let widths_objnum = self.write_widths(f, first, last);
            let names = fm.encname.as_ref().and_then(|e| self.rt.ext.fonts.output.encodings.get(e)).map(|e| e.glyph_names.clone());
            let fd = &mut self.rt.ext.fonts.output.descriptors[descriptor];
            match names {
                Some(names) => {
                    if fm.subsetted {
                        for &c in &used {
                            let g = &names[c as usize];
                            if g != NOTDEF {
                                fd.glyphs.insert(g.clone());
                            }
                        }
                    }
                    if fm.kind != FontKind::Type1 {
                        fd.used_chars.extend(&used);
                    }
                }
                None => fd.used_chars.extend(&used),
            }
            if fm.kind != FontKind::Type1 {
                self.write_font_descriptor(descriptor);
            }
            self.register_dictionary(fm, objnum, f, descriptor, encoding, first, last, widths_objnum);
        } else {
            let widths_objnum = self.write_widths(f, first, last);
            descriptor = self.new_descriptor(&fm, f);
            self.write_font_descriptor(descriptor);
            if fm.std_t1font.is_none() {
                self.pdftex_warn(&format!(
                    "font `{}' is not a standard font; I suppose it is available to your PDF viewer then",
                    fm.ps_name.as_deref().unwrap_or("")
                ));
            }
            self.register_dictionary(fm, objnum, f, descriptor, encoding, first, last, widths_objnum);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn register_dictionary(
        &mut self,
        fm: Arc<FmEntry>,
        objnum: i32,
        tex_font: i32,
        descriptor: usize,
        encoding: Option<String>,
        first_char: i32,
        last_char: i32,
        widths_objnum: i32,
    ) {
        let fo = FontDictionary { fm: fm.clone(), objnum, tex_font, descriptor, encoding, first_char, last_char, widths_objnum };
        if fm.kind == FontKind::Type1 {
            self.rt.ext.fonts.output.dictionaries.insert(fm.tfm_name.clone(), fo);
        } else {
            self.write_font_dictionary(&fo);
        }
    }

    fn write_font_name(&mut self, fd: usize, key: Option<&str>) {
        let d = &self.rt.ext.fonts.output.descriptors[fd];
        let mut text = String::from("/");
        if let Some(key) = key {
            text.push_str(&format!("{key} /"));
        }
        if let Some(tag) = &d.subset_tag {
            text.push_str(&format!("{tag}+"));
        }
        text.push_str(&format!("{}\n", d.fontname));
        self.pdf_printf(&text);
    }

    fn write_font_file(&mut self, fd: usize) {
        let d = self.rt.ext.fonts.output.descriptors[fd].clone();
        let fm = d.fm.clone();
        if fm.kind != FontKind::Type1 {
            panic!("pdfTeX: embedding {:?} fonts is not supported yet ({})", fm.kind, fm.tfm_name);
        }
        let ff_name = fm.ff_name.clone().unwrap();
        let Some((path, bytes)) = self.find_font_file(&ff_name, SearchKind::Type1) else {
            self.pdftex_warn(&format!("cannot open Type 1 font file for reading: {ff_name}"));
            return;
        };
        let (open, close) = if fm.subsetted { ("<", ">") } else { ("<<", ">>") };
        self.print_bytes(format!("{open}{path}").as_bytes());
        let mut used_tags = std::mem::take(&mut self.rt.ext.fonts.output.subset_tags);
        let result = t1subset::write_t1(t1subset::T1Request {
            font_file: &bytes,
            file_name: &path,
            subset: fm.subsetted,
            slant: fm.slant,
            extend: fm.extend,
            fontname: d.fontname.clone(),
            glyphs: d.glyphs.clone(),
            used_chars: d.used_chars.clone(),
            all_glyphs: false,
            used_tags: &mut used_tags,
        });
        self.rt.ext.fonts.output.subset_tags = used_tags;
        self.print_bytes(close.as_bytes());
        let out = result.unwrap_or_else(|e| panic!("pdfTeX error (font {ff_name}): {e}"));
        self.warn_all(out.warnings.clone());
        {
            let fdm = &mut self.rt.ext.fonts.output.descriptors[fd];
            fdm.ff_found = true;
            fdm.fontname = out.fontname.clone();
            fdm.subset_tag = out.subset_tag.clone();
            fdm.glyphs = out.glyphs.clone();
            fdm.builtin_glyph_names = out.builtin_glyph_names.clone();
            let dims = &out.dims;
            for (k, v) in [
                (ASCENT, dims.ascent),
                (CAPHEIGHT, dims.capheight),
                (DESCENT, dims.descent),
                (ITALIC_ANGLE, dims.italic_angle),
                (STEMV, dims.stemv),
                (XHEIGHT, dims.xheight),
                (FONTBBOX1, dims.fontbbox[0]),
                (FONTBBOX2, dims.fontbbox[1]),
                (FONTBBOX3, dims.fontbbox[2]),
                (FONTBBOX4, dims.fontbbox[3]),
            ] {
                if let Some(v) = v {
                    fdm.dims[k] = Dim { val: v, set: true };
                }
            }
        }
        let objnum = self.pdfnewobjnum();
        self.rt.ext.fonts.output.descriptors[fd].ff_objnum = objnum;
        self.pdfbegindict(objnum, 0);
        self.pdf_printf(&format!("/Length1 {}\n/Length2 {}\n/Length3 {}\n", out.length1, out.length2, out.length3));
        self.pdfbeginstream();
        for chunk in out.data.chunks(4096) {
            self.pdf_out_bytes(chunk);
        }
        self.pdfendstream();
    }

    fn write_font_descriptor(&mut self, fd: usize) {
        const STD_FLAGS: [i32; 14] = [
            1 + 2 + (1 << 5),
            1 + 2 + (1 << 5) + (1 << 18),
            1 + 2 + (1 << 5) + (1 << 6),
            1 + 2 + (1 << 5) + (1 << 6) + (1 << 18),
            1 << 5,
            (1 << 5) + (1 << 18),
            (1 << 5) + (1 << 6),
            (1 << 5) + (1 << 6) + (1 << 18),
            4,
            2 + (1 << 5),
            2 + (1 << 5) + (1 << 18),
            2 + (1 << 5) + (1 << 6),
            2 + (1 << 5) + (1 << 6) + (1 << 18),
            4,
        ];
        let fm = self.rt.ext.fonts.output.descriptors[fd].fm.clone();
        if fm.ff_name.is_some() {
            self.write_font_file(fd);
        }
        if self.rt.ext.fonts.output.descriptors[fd].objnum == 0 {
            let n = self.pdfnewobjnum();
            self.rt.ext.fonts.output.descriptors[fd].objnum = n;
        }
        let d = self.rt.ext.fonts.output.descriptors[fd].clone();
        self.pdfbegindict(d.objnum, 1);
        self.pdf_printf("/Type /FontDescriptor\n");
        self.write_font_name(fd, Some("FontName"));
        let flags = match fm.fd_flags {
            Some(flags) => flags,
            None if d.ff_found => FD_FLAGS_DEFAULT_EMBED,
            None => {
                let flags = fm.std_t1font.map_or(FD_FLAGS_DEFAULT_NON_EMBED, |k| STD_FLAGS[k]);
                self.pdftex_warn(&format!(
                    "No flags specified for non-embedded font `{}' ({}) (I'm using {flags}): fix your map entry.",
                    fm.ps_name.as_deref().unwrap_or("No name given"),
                    fm.tfm_name
                ));
                flags
            }
        };
        self.pdf_printf(&format!("/Flags {flags}\n"));
        self.write_font_metrics(fd);
        if d.ff_found {
            if self.getpdfomitcharset() == 0 && fm.subsetted && fm.kind == FontKind::Type1 {
                let mut text = String::from("/CharSet (");
                for g in &d.glyphs {
                    text.push('/');
                    text.push_str(g);
                }
                text.push_str(")\n");
                self.pdf_printf(&text);
            }
            self.pdf_printf(&format!("/FontFile {} 0 R\n", d.ff_objnum));
        }
        self.pdfenddict();
    }

    fn write_font_metrics(&mut self, fd: usize) {
        let mut p = self.rt.ext.fonts.output.descriptors[fd].dims;
        let bbox_set = p[FONTBBOX1].set && p[FONTBBOX2].set && p[FONTBBOX3].set && p[FONTBBOX4].set;
        if !bbox_set {
            let name = self.rt.ext.fonts.output.descriptors[fd].fm.ff_name.clone().unwrap_or_default();
            self.pdftex_warn(&format!("font `{name}' doesn't have a BoundingBox"));
        } else {
            for (k, from) in [(ASCENT, FONTBBOX4), (DESCENT, FONTBBOX2), (CAPHEIGHT, FONTBBOX4)] {
                if !p[k].set {
                    p[k] = Dim { val: p[from].val, set: true };
                }
            }
            self.rt.ext.fonts.output.descriptors[fd].dims = p;
            self.pdf_printf(&format!(
                "/FontBBox [{} {} {} {}]\n",
                p[FONTBBOX1].val, p[FONTBBOX2].val, p[FONTBBOX3].val, p[FONTBBOX4].val
            ));
        }
        let mut text = String::new();
        for (k, name) in DIM_NAMES.iter().enumerate() {
            if p[k].set {
                text.push_str(&format!("/{name} {}\n", p[k].val));
            }
        }
        self.pdf_printf(&text);
    }

    fn write_font_dictionary(&mut self, fo: &FontDictionary) {
        let d = self.rt.ext.fonts.output.descriptors[fo.descriptor].clone();
        let mut tounicode = 0;
        if (self.fixedgentounicode > 0 && !self.pdffontnobuiltintounicode[fo.tex_font]) || fo.fm.tfm_name == "dummy-space" {
            let enc = fo.encoding.clone().or_else(|| fo.fm.encname.clone());
            let names = enc.as_ref().and_then(|e| self.rt.ext.fonts.output.encodings.get(e)).map(|e| e.glyph_names.clone());
            if let Some(names) = names {
                let names: Vec<Option<String>> = names.iter().map(|n| Some(n.clone())).collect();
                tounicode = self.write_tounicode(&names, &fo.fm.tfm_name, enc.as_deref());
            } else if fo.fm.kind == FontKind::Type1 {
                let names = d.builtin_glyph_names.clone().unwrap_or_else(|| panic!("pdfTeX error: builtin glyph names is empty"));
                tounicode = self.write_tounicode(&names, &fo.fm.tfm_name, None);
            }
        }
        self.pdfbegindict(fo.objnum, 1);
        self.pdf_printf("/Type /Font\n/Subtype /");
        self.pdf_printf(if fo.fm.kind == FontKind::TrueType { "TrueType\n" } else { "Type1\n" });
        self.write_font_name(fo.descriptor, Some("BaseFont"));
        self.pdf_printf(&format!("/FontDescriptor {} 0 R\n", d.objnum));
        self.pdf_printf(&format!(
            "/FirstChar {}\n/LastChar {}\n/Widths {} 0 R\n",
            fo.first_char, fo.last_char, fo.widths_objnum
        ));
        if matches!(fo.fm.kind, FontKind::Type1 | FontKind::OpenType) {
            if let Some(e) = fo.encoding.as_ref().and_then(|e| self.rt.ext.fonts.output.encodings.get(e)) {
                if e.objnum != 0 {
                    self.pdf_printf(&format!("/Encoding {} 0 R\n", e.objnum));
                }
            }
        }
        if tounicode != 0 {
            self.pdf_printf(&format!("/ToUnicode {tounicode} 0 R\n"));
        }
        let attr = self.pdffontattr[fo.tex_font];
        if attr != 0 && !self.tex_string(attr).is_empty() {
            self.pdfprint(attr);
            self.pdf_printf("\n");
        }
        self.pdfenddict();
    }

    pub(crate) fn write_font_stuff(&mut self) {
        let ordered: Vec<usize> = self.rt.ext.fonts.output.descriptor_by_file.values().copied().collect();
        for fd in ordered {
            self.write_font_descriptor(fd);
        }
        let encodings: Vec<(Arc<Vec<String>>, BTreeSet<u8>, i32)> = self
            .rt
            .ext
            .fonts
            .output
            .encodings
            .values()
            .filter(|e| e.objnum != 0)
            .map(|e| (e.glyph_names.clone(), e.used.clone(), e.objnum))
            .collect();
        for (names, used, objnum) in encodings {
            self.pdfbegindict(objnum, 1);
            let mut text = String::from("/Type /Encoding\n/Differences [");
            let mut previous = -2;
            for c in used {
                let c = c as i32;
                if c == previous + 1 {
                    text.push_str(&format!("/{}", names[c as usize]));
                } else if previous == -2 {
                    text.push_str(&format!("{c}/{}", names[c as usize]));
                } else {
                    text.push_str(&format!(" {c}/{}", names[c as usize]));
                }
                previous = c;
            }
            text.push_str("]\n");
            self.pdf_printf(&text);
            self.pdfenddict();
        }
        let dictionaries: Vec<FontDictionary> = self.rt.ext.fonts.output.dictionaries.values().cloned().collect();
        for fo in dictionaries {
            self.write_font_dictionary(&fo);
        }
    }

    pub(crate) fn do_pdf_font(&mut self, objnum: i32, f: i32) {
        let (first, last) = self.char_range(f);
        if first > last {
            return;
        }
        let fm = if self.has_fm_entry(f) { self.map_entry(f) } else { None };
        match fm {
            Some(fm) if fm.kind != FontKind::Pk => self.create_font_dictionary(fm, objnum, f),
            _ => {
                let name = String::from_utf8_lossy(&self.tex_string(self.fontname[f])).into_owned();
                panic!("pdfTeX: font {name} has no map entry and PK (bitmap) fonts are not supported yet");
            }
        }
    }

    fn glyph_unicode(&self, name: &str, tfm: &str) -> (i32, Option<String>) {
        let table = &self.rt.ext.glyph_unicode;
        if name == NOTDEF {
            return (UNI_UNDEF, None);
        }
        let s = name.split('.').next().unwrap_or("");
        if s.is_empty() {
            return (UNI_UNDEF, None);
        }
        if s.contains('_') {
            let mut seq = String::new();
            for part in s.split('_') {
                match self.glyph_unicode(part, tfm) {
                    (UNI_UNDEF, _) => {}
                    (UNI_STRING | UNI_EXTRA_STRING, Some(text)) => seq.push_str(&text),
                    (code, _) => seq.push_str(&utf16be(code)),
                }
            }
            return (UNI_EXTRA_STRING, Some(seq));
        }
        for key in [format!("tfm:{tfm}/{s}"), s.to_string()] {
            if let Some(entry) = table.get(key.as_bytes()) {
                let seq = (entry.code == UNI_STRING).then(|| String::from_utf8_lossy(&entry.seq).into_owned());
                return (entry.code, seq);
            }
        }
        if let Some(hex) = s.strip_prefix("uni") {
            return match check_unicode_value(hex, true) {
                Some(code) if hex.len() == 4 => (code, None),
                Some(_) => (UNI_EXTRA_STRING, Some(hex.to_string())),
                None => (UNI_UNDEF, None),
            };
        }
        if let Some(hex) = s.strip_prefix('u') {
            if let Some(code) = check_unicode_value(hex, false) {
                return (code, None);
            }
        }
        (UNI_UNDEF, None)
    }

    fn write_tounicode(&mut self, glyph_names: &[Option<String>], tfm: &str, encname: Option<&str>) -> i32 {
        if self.rt.ext.glyph_unicode.is_empty() {
            self.pdftex_warn("no GlyphToUnicode entry has been inserted yet!");
            self.fixedgentounicode = 0;
            return 0;
        }
        let name = match encname {
            Some(enc) => match enc.strip_suffix(".enc") {
                Some(stem) => format!("{tfm}-{stem}"),
                None => {
                    self.pdftex_warn(&format!("Dubious encoding file name: `{enc}'"));
                    format!("{tfm}-{enc}")
                }
            },
            None => format!("{tfm}-builtin"),
        };
        let objnum = self.pdfnewobjnum();
        self.pdfbegindict(objnum, 0);
        self.pdfbeginstream();
        let mut text = format!(
            "%!PS-Adobe-3.0 Resource-CMap\n%%DocumentNeededResources: ProcSet (CIDInit)\n\
             %%IncludeResource: ProcSet (CIDInit)\n%%BeginResource: CMap (TeX-{name}-0)\n\
             %%Title: (TeX-{name}-0 TeX {name} 0)\n%%Version: 1.000\n%%EndComments\n\
             /CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo\n\
             << /Registry (TeX)\n/Ordering ({name})\n/Supplement 0\n>> def\n/CMapName /TeX-{name}-0 def\n\
             /CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
        );
        let mut gtab: Vec<(i32, Option<String>)> = (0..256)
            .map(|i| match glyph_names.get(i).and_then(|g| g.as_deref()) {
                Some(g) => self.glyph_unicode(g, tfm),
                None => (UNI_UNDEF, None),
            })
            .collect();
        gtab.push((UNI_UNDEF, None));
        let last_byte_valid = |first: usize, current: usize, code: i32| {
            let s = utf16be(code);
            let l = i64::from_str_radix(&s[s.len() - 2..], 16).unwrap();
            l < 255 - (current as i64 - first as i64)
        };
        let mut range_size = [0usize; 257];
        let mut i = 0;
        while i < 256 {
            match gtab[i].0 {
                UNI_STRING | UNI_EXTRA_STRING => {
                    range_size[i] = 1;
                    i += 1;
                }
                UNI_UNDEF => i += 1,
                _ => {
                    let j = i;
                    while i < 256 && gtab[i + 1].0 >= 0 && gtab[i].0 + 1 == gtab[i + 1].0 && last_byte_valid(j, i, gtab[i].0) {
                        i += 1;
                    }
                    i += 1;
                    range_size[j] = i - j;
                }
            }
        }
        let chars: Vec<usize> = {
            let mut v = Vec::new();
            let mut i = 0;
            while i < 256 {
                match range_size[i] {
                    0 => i += 1,
                    1 => {
                        v.push(i);
                        i += 1;
                    }
                    n => i += n,
                }
            }
            v
        };
        let ranges: Vec<usize> = {
            let mut v = Vec::new();
            let mut i = 0;
            while i < 256 {
                match range_size[i] {
                    0 | 1 => i += 1,
                    n => {
                        v.push(i);
                        i += n;
                    }
                }
            }
            v
        };
        let mut write_groups = |items: &[usize], kind: &str, line: &dyn Fn(usize) -> String| {
            let mut chunks: Vec<&[usize]> = items.chunks(100).collect();
            if chunks.is_empty() {
                chunks.push(&[]);
            }
            for chunk in chunks {
                text.push_str(&format!("{} begin{kind}\n", chunk.len()));
                for &i in chunk {
                    text.push_str(&line(i));
                }
                text.push_str(&format!("end{kind}\n"));
            }
        };
        write_groups(&ranges, "bfrange", &|i| {
            format!("<{:02X}> <{:02X}> <{}>\n", i, i + range_size[i] - 1, utf16be(gtab[i].0))
        });
        write_groups(&chars, "bfchar", &|i| match &gtab[i] {
            (_, Some(seq)) => format!("<{i:02X}> <{seq}>\n"),
            (code, None) => format!("<{i:02X}> <{}>\n", utf16be(*code)),
        });
        text.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n%%EndResource\n%%EOF\n");
        self.pdf_printf(&text);
        self.pdfendstream();
        objnum
    }
}

/// Font state of a pdfTeX run: the map database and what has been written.
#[derive(Clone, Default)]
pub struct FontState {
    pub maps: FontMaps,
    pub output: FontOutput,
    map_entries: Vec<Arc<FmEntry>>,
    /// pdfTeX shares one font object between fonts whose map entries are identical, so every
    /// font with the same TFM name must get the same entry number.
    entry_numbers: HashMap<String, i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_line_with_encoding_and_subset() {
        let mut w = Vec::new();
        let fm = scan_map_line(b"ec-lmr10 LMRoman10-Regular \"enc-ec ReEncodeFont\" <lm-ec.enc <lmr10.pfb", &mut w).unwrap();
        assert_eq!(fm.tfm_name, "ec-lmr10");
        assert_eq!(fm.ps_name.as_deref(), Some("LMRoman10-Regular"));
        assert_eq!(fm.encname.as_deref(), Some("lm-ec.enc"));
        assert_eq!(fm.ff_name.as_deref(), Some("lmr10.pfb"));
        assert!(fm.included && fm.subsetted);
        assert!(w.is_empty());
    }

    #[test]
    fn map_line_slant_and_full_embedding() {
        let mut w = Vec::new();
        let fm = scan_map_line(b"rptmro Times-Roman \".167 SlantFont TeXBase1Encoding ReEncodeFont\" <8r.enc <<utmr8a.pfb", &mut w).unwrap();
        assert_eq!(fm.slant, 167);
        assert!(fm.included && !fm.subsetted);
    }

    #[test]
    fn builtin_font_without_file() {
        let mut w = Vec::new();
        let fm = scan_map_line(b"ptmr8r Times-Roman \"TeXBase1Encoding ReEncodeFont\" <8r.enc", &mut w).unwrap();
        assert!(fm.is_builtin());
        assert_eq!(fm.std_t1font, Some(9));
    }
}
