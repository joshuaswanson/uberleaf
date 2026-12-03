//! Type 1 font embedding and subsetting, ported from pdfTeX's `writet1.c`
//! (plus `make_subset_tag` from `utils.c`), producing byte-identical font
//! programs.
//!
//! API:
//! - [`write_t1`] takes a [`T1Request`] (raw `.pfb`/`.pfa` bytes, map-entry
//!   SlantFont/ExtendFont ×1000, `subset` = `<font` vs `<<font`, the glyph
//!   names collected so far, the char codes used with the builtin encoding, and
//!   the set of subset tags already handed out) and returns a [`T1Output`]: the
//!   FontFile stream contents with `/Length1..3`, the font name, subset tag,
//!   the FontDescriptor values read from the font, the final glyph set (for
//!   `/CharSet`), the builtin encoding and the warnings pdfTeX would print.
//! - [`load_enc_file`] parses a `.enc` file into 256 glyph names.
//! - [`make_subset_tag`] computes the 6-letter subset tag.
//!
//! Errors are pdfTeX's fatal `pdftex_fail` messages; warnings are the message
//! bodies of `pdftex_warn`, without the `pdfTeX warning: ... (file ...)` prefix.
//! pdfTeX never copies the cleartext trailer (`fixedcontent` is false), so
//! `length3` is always 0.

use md5::{Digest, Md5};
use std::collections::{BTreeSet, HashSet};
use std::ops::Bound;

const NOTDEF: &str = ".notdef";
const N: &str = NOTDEF;

#[rustfmt::skip]
const STANDARD_GLYPH_NAMES: [&str; 256] = [
     N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, 
    N, "space", "exclam", "quotedbl", "numbersign", "dollar", "percent", "ampersand", "quoteright", 
    "parenleft", "parenright", "asterisk", "plus", "comma", "hyphen", "period", "slash", "zero", 
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "colon", "semicolon", 
    "less", "equal", "greater", "question", "at", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", 
    "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z", "bracketleft", 
    "backslash", "bracketright", "asciicircum", "underscore", "quoteleft", "a", "b", "c", "d", "e", 
    "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", 
    "y", "z", "braceleft", "bar", "braceright", "asciitilde", N, N, N, N, N, N, N, N, N, N, N, N, 
    N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, N, "exclamdown", "cent", 
    "sterling", "fraction", "yen", "florin", "section", "currency", "quotesingle", "quotedblleft", 
    "guillemotleft", "guilsinglleft", "guilsinglright", "fi", "fl", N, "endash", "dagger", 
    "daggerdbl", "periodcentered", N, "paragraph", "bullet", "quotesinglbase", "quotedblbase", 
    "quotedblright", "guillemotright", "ellipsis", "perthousand", N, "questiondown", N, "grave", 
    "acute", "circumflex", "tilde", "macron", "breve", "dotaccent", "dieresis", N, "ring", 
    "cedilla", N, "hungarumlaut", "ogonek", "caron", "emdash", N, N, N, N, N, N, N, N, N, N, N, N, 
    N, N, N, N, "AE", N, "ordfeminine", N, N, N, N, "Lslash", "Oslash", "OE", "ordmasculine", N, N, 
    N, N, N, "ae", N, N, N, "dotlessi", N, N, "lslash", "oslash", "oe", "germandbls", N, N, N, N
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontDims {
    pub ascent: Option<i32>,
    pub capheight: Option<i32>,
    pub descent: Option<i32>,
    pub italic_angle: Option<i32>,
    pub stemv: Option<i32>,
    pub xheight: Option<i32>,
    pub fontbbox: [Option<i32>; 4],
}

pub struct T1Request<'a> {
    pub font_file: &'a [u8],
    pub file_name: &'a str,
    pub subset: bool,
    pub slant: i32,
    pub extend: i32,
    pub fontname: String,
    pub glyphs: BTreeSet<String>,
    pub used_chars: BTreeSet<u8>,
    pub all_glyphs: bool,
    pub used_tags: &'a mut HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct T1Output {
    pub data: Vec<u8>,
    pub length1: usize,
    pub length2: usize,
    pub length3: usize,
    pub fontname: String,
    pub subset_tag: Option<String>,
    pub dims: FontDims,
    pub glyphs: BTreeSet<String>,
    pub builtin_glyph_names: Option<Vec<Option<String>>>,
    pub warnings: Vec<String>,
}

type Res<T> = Result<T, String>;

const EOF: i32 = -1;
const EEXEC_STR: &[u8] = b"currentfile eexec";
const CHARSTRINGS: &[u8] = b"/CharStrings";
const C1: u32 = 52845;
const C2: u32 = 22719;
const CS_KEY: u16 = 4330;
const EEXEC_KEY: u16 = 55665;
const POST_SUBRS_SCAN: usize = 5;

const CS_CALLSUBR: usize = 10;
const CS_RETURN: u8 = 11;
const CS_ESCAPE: usize = 12;
const CS_1BYTE_MAX: usize = 32;
const CS_SEAC: usize = CS_1BYTE_MAX + 6;
const CS_DIV: usize = CS_1BYTE_MAX + 12;
const CS_CALLOTHERSUBR: usize = CS_1BYTE_MAX + 16;
const CS_POP: usize = CS_1BYTE_MAX + 17;
const CS_MAX: usize = CS_1BYTE_MAX + 34;

#[derive(Clone, Copy)]
struct CcEntry {
    nargs: usize,
    bottom: bool,
    clear: bool,
}

fn cc_entry(cmd: usize) -> Option<CcEntry> {
    let e = |nargs, bottom, clear| Some(CcEntry { nargs, bottom, clear });
    match cmd {
        1 | 3 | 5 | 13 | 21 => e(2, true, true),
        4 | 6 | 7 | 22 => e(1, true, true),
        8 => e(6, true, true),
        9 | 14 => e(0, false, true),
        CS_CALLSUBR => e(1, false, false),
        11 => e(0, false, false),
        30 | 31 => e(4, true, true),
        32 => e(0, false, true),
        33 | 34 => e(6, true, true),
        CS_SEAC => e(5, true, true),
        39 => e(4, true, true),
        CS_DIV => e(2, false, false),
        CS_CALLOTHERSUBR | CS_POP => e(0, false, false),
        65 => e(2, true, true),
        _ => None,
    }
}

const CS_TOKEN_PAIRS: [(&str, &str); 4] = [
    (" RD", "NP"),
    (" -|", "|"),
    (" RD", "noaccess put"),
    (" -|", "noaccess put"),
];

const FONTBBOX1_CODE: usize = 6;
const FONTNAME_CODE: usize = 10;
const STEMV_CODE: usize = 4;
const FONT_KEYS: [(usize, &str); 8] = [
    (0, "Ascender"),
    (1, "CapHeight"),
    (2, "Descender"),
    (3, "ItalicAngle"),
    (STEMV_CODE, "StdVW"),
    (5, "XHeight"),
    (FONTBBOX1_CODE, "FontBBox"),
    (FONTNAME_CODE, "FontName"),
];

#[derive(Clone, Default)]
struct CsEntry {
    name: String,
    data: Vec<u8>,
    cslen: u16,
    used: bool,
    valid: bool,
}

#[derive(PartialEq, Eq)]
enum Encoding {
    Standard,
    Builtin,
}

fn cstr(s: &[u8]) -> &[u8] {
    match s.iter().position(|&b| b == 0) {
        Some(i) => &s[..i],
        None => s,
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn lossy(s: &[u8]) -> String {
    String::from_utf8_lossy(s).into_owned()
}

fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn str_suffix(buf: &[u8], s: &[u8]) -> bool {
    let mut end = buf.len();
    if end > 0 && buf[end - 1] == 10 {
        end -= 1;
    }
    end >= s.len() && &buf[end - s.len()..end] == s
}

fn append_char_to_buf(c: &mut i32, buf: &mut Vec<u8>) {
    if *c == 9 {
        *c = 32;
    }
    if *c == 13 || *c == EOF {
        *c = 10;
    }
    if *c != 32 || buf.last().is_some_and(|&b| b != 32) {
        buf.push(*c as u8);
    }
}

fn append_eol(buf: &mut Vec<u8>) {
    let n = buf.len();
    if n > 1 && buf[n - 1] != 10 {
        buf.push(10);
    }
    let n = buf.len();
    if n > 2 && buf[n - 2] == 32 {
        buf[n - 2] = 10;
        buf.pop();
    }
}

fn eol(buf: &mut Vec<u8>, from: usize) {
    if buf.len() - from > 1 && buf.last() != Some(&10) {
        buf.push(10);
    }
}

fn remove_eol(s: &[u8]) -> String {
    let s = cstr(s);
    lossy(s.strip_suffix(b"\n").unwrap_or(s))
}

/// A `sscanf`-style cursor over a C string.
struct Scanner<'s> {
    s: &'s [u8],
    i: usize,
}

impl<'s> Scanner<'s> {
    fn new(s: &'s [u8]) -> Self {
        Scanner { s: cstr(s), i: 0 }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ws(&mut self) {
        while self.peek().is_some_and(is_c_space) {
            self.i += 1;
        }
    }

    fn lit(&mut self, l: &str) -> bool {
        if self.s[self.i..].starts_with(l.as_bytes()) {
            self.i += l.len();
            true
        } else {
            false
        }
    }

    /// `%i`: strtol with base 0.
    fn int(&mut self) -> Option<i64> {
        self.ws();
        let mut j = self.i;
        let neg = match self.s.get(j) {
            Some(b'-') => {
                j += 1;
                true
            }
            Some(b'+') => {
                j += 1;
                false
            }
            _ => false,
        };
        let at = |k: usize| self.s.get(k).copied().unwrap_or(0);
        let (radix, start) = if at(j) == b'0'
            && (at(j + 1) == b'x' || at(j + 1) == b'X')
            && at(j + 2).is_ascii_hexdigit()
        {
            (16, j + 2)
        } else if at(j) == b'0' {
            (8, j)
        } else {
            (10, j)
        };
        let mut k = start;
        let mut v: i64 = 0;
        while let Some(d) = (at(k) as char).to_digit(radix) {
            v = v.saturating_mul(radix as i64).saturating_add(d as i64);
            k += 1;
        }
        if k == start {
            return None;
        }
        self.i = k;
        Some(if neg { -v } else { v })
    }

    /// `%g`: the longest decimal float prefix, rounded like strtof.
    fn float(&mut self) -> Option<f32> {
        self.ws();
        let at = |k: usize| self.s.get(k).copied().unwrap_or(0);
        let mut k = self.i;
        if at(k) == b'+' || at(k) == b'-' {
            k += 1;
        }
        let mut digits = 0;
        while at(k).is_ascii_digit() {
            k += 1;
            digits += 1;
        }
        if at(k) == b'.' {
            k += 1;
            while at(k).is_ascii_digit() {
                k += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return None;
        }
        if at(k) == b'e' || at(k) == b'E' {
            let mut e = k + 1;
            if at(e) == b'+' || at(e) == b'-' {
                e += 1;
            }
            if at(e).is_ascii_digit() {
                while at(e).is_ascii_digit() {
                    e += 1;
                }
                k = e;
            }
        }
        let text = std::str::from_utf8(&self.s[self.i..k]).ok()?;
        let text = text.strip_prefix('+').unwrap_or(text);
        let text = text.strip_suffix('.').unwrap_or(text);
        let text = if let Some(rest) = text.strip_prefix("-.") {
            format!("-0.{rest}")
        } else if let Some(rest) = text.strip_prefix('.') {
            format!("0.{rest}")
        } else {
            text.replace(".e", "e").replace(".E", "E")
        };
        let v = text.parse::<f32>().ok()?;
        self.i = k;
        Some(v)
    }

    /// `%255s`
    fn word(&mut self) -> Option<&'s [u8]> {
        self.ws();
        let start = self.i;
        while self.peek().is_some_and(|b| !is_c_space(b)) && self.i - start < 255 {
            self.i += 1;
        }
        (self.i > start).then(|| &self.s[start..self.i])
    }
}

/// C's `printf("%g", v)`.
fn fmt_g(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let sci = format!("{:.5e}", v);
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let strip = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if !(-4..6).contains(&exp) {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", strip(mant), sign, exp.abs())
    } else {
        strip(&format!("{:.*}", (5 - exp) as usize, v))
    }
}

fn md5_tag(glyphs: &BTreeSet<String>, fontname: &str, j: i32) -> String {
    let mut h = Md5::new();
    for g in glyphs {
        h.update(g.as_bytes());
        h.update(b" ");
    }
    h.update(fontname.as_bytes());
    h.update(j.to_le_bytes());
    let d = h.finalize();
    let mut a = [0i32; 6];
    a[0] = d[..13].iter().map(|&b| b as i32).sum();
    for i in 1..6 {
        a[i] = a[i - 1] - d[i - 1] as i32 + d[(i + 12) % 16] as i32;
    }
    a.iter().map(|&x| (b'A' + (x % 26) as u8) as char).collect()
}

/// `make_subset_tag` from pdfTeX's utils.c. Returns the tag (also recorded in
/// `used_tags`) and the collision warning pdfTeX prints, if any.
pub fn make_subset_tag(
    glyphs: &BTreeSet<String>,
    fontname: &str,
    used_tags: &mut HashSet<String>,
) -> (String, Option<String>) {
    let mut j = 0;
    let tag = loop {
        let tag = md5_tag(glyphs, fontname, j);
        j += 1;
        assert!(j < 100, "make_subset_tag: too many collisions");
        if !used_tags.contains(&tag) {
            break tag;
        }
    };
    used_tags.insert(tag.clone());
    let warning = (j > 2).then(|| {
        format!("\nmake_subset_tag(): subset-tag collision, resolved in round {j}.\n")
    });
    (tag, warning)
}

/// Parses a `.enc` encoding file into 256 glyph names (`.notdef` for unset
/// slots), as pdfTeX's `load_enc_file`.
pub fn load_enc_file(bytes: &[u8], name: &str) -> Result<Vec<String>, String> {
    let fail = |msg: String| format!("(file {name}): {msg}");
    let mut pos = 0usize;
    let mut eof = false;
    let mut line = Vec::new();
    let mut getline = |line: &mut Vec<u8>| -> Res<()> {
        loop {
            if eof {
                return Err(fail("unexpected end of file".into()));
            }
            line.clear();
            loop {
                let mut c = match bytes.get(pos) {
                    Some(&b) => {
                        pos += 1;
                        b as i32
                    }
                    None => {
                        eof = true;
                        EOF
                    }
                };
                append_char_to_buf(&mut c, line);
                if c == 10 {
                    break;
                }
            }
            append_eol(line);
            if line.len() >= 2 && line[0] != b'%' {
                return Ok(());
            }
        }
    };
    let mut names = vec![NOTDEF.to_string(); 256];
    getline(&mut line)?;
    let Some(open) = line.iter().position(|&b| b == b'[').filter(|_| line[0] == b'/') else {
        return Err(fail(format!(
            "invalid encoding vector (a name or `[' missing): `{}'",
            remove_eol(&line)
        )));
    };
    let mut r = open + 1;
    if line.get(r) == Some(&b' ') {
        r += 1;
    }
    let mut count = 0usize;
    loop {
        let at = |line: &[u8], k: usize| line.get(k).copied().unwrap_or(10);
        while at(&line, r) == b'/' {
            r += 1;
            let start = r;
            while !matches!(at(&line, r), b' ' | 10 | b']' | b'/') {
                r += 1;
            }
            let glyph = lossy(&line[start..r]);
            if at(&line, r) == b' ' {
                r += 1;
            }
            if count > 255 {
                return Err(fail("encoding vector contains more than 256 names".into()));
            }
            if glyph != NOTDEF {
                names[count] = glyph;
            }
            count += 1;
        }
        let c = at(&line, r);
        if c != 10 && c != b'%' {
            if line[r..].starts_with(b"] def") {
                return Ok(names);
            }
            return Err(fail(format!(
                "invalid encoding vector: a name or `] def' expected: `{}'",
                remove_eol(&line)
            )));
        }
        getline(&mut line)?;
        r = 0;
    }
}

struct Input<'a> {
    data: &'a [u8],
    pos: usize,
    eof: bool,
}

impl Input<'_> {
    fn getc(&mut self) -> i32 {
        match self.data.get(self.pos) {
            Some(&b) => {
                self.pos += 1;
                b as i32
            }
            None => {
                self.eof = true;
                EOF
            }
        }
    }
}

fn crypt_step(cipher: u8, r: u16) -> u16 {
    ((cipher as u32 + r as u32).wrapping_mul(C1).wrapping_add(C2)) as u16
}

fn cdecrypt(cipher: u8, cr: &mut u16) -> u8 {
    let plain = cipher ^ (*cr >> 8) as u8;
    *cr = crypt_step(cipher, *cr);
    plain
}

fn cencrypt(plain: u8, cr: &mut u16) -> u8 {
    let cipher = plain ^ (*cr >> 8) as u8;
    *cr = crypt_step(cipher, *cr);
    cipher
}

fn hexval(c: u8) -> i32 {
    match c {
        b'A'..=b'F' => (c - b'A' + 10) as i32,
        b'a'..=b'f' => (c - b'a' + 10) as i32,
        b'0'..=b'9' => (c - b'0') as i32,
        _ => -1,
    }
}

struct T1<'a> {
    inp: Input<'a>,
    file_name: &'a str,
    slant: i32,
    extend: i32,
    subset: bool,
    all_glyphs: bool,
    fontname: String,
    gl: BTreeSet<String>,
    dims: [Option<i32>; 10],
    warnings: Vec<String>,

    out: Vec<u8>,
    save_offset: usize,
    length1: usize,
    length2: usize,
    fontname_offset: Option<usize>,

    pfa: bool,
    block_length: i64,
    dr: u16,
    er: u16,
    in_eexec: u8,
    cs: bool,
    scan: bool,
    synthetic: bool,
    eexec_encrypt: bool,
    len_iv: i32,
    last_hexbyte: u8,
    encoding: Encoding,

    line: Vec<u8>,
    cslen: u16,
    cs_start: usize,

    cs_tab: Vec<CsEntry>,
    cs_size: i32,
    cs_size_pos: usize,
    cs_dict_start: Vec<u8>,
    cs_dict_end: Vec<u8>,
    cs_notdef: Option<usize>,
    cs_token_pair: Option<(&'static str, &'static str)>,
    subr_tab: Option<Vec<CsEntry>>,
    subr_size: i32,
    subr_size_pos: usize,
    subr_max: i32,
    subr_array_start: Vec<u8>,
    subr_array_end: Vec<u8>,

    cc_stack: Vec<i32>,
    last_arg_othersubr3: i32,
    subset_tag: Option<String>,
}

impl<'a> T1<'a> {
    fn fail<T>(&self, msg: impl Into<String>) -> Res<T> {
        Err(format!("(file {}): {}", self.file_name, msg.into()))
    }

    fn line_fail<T>(&self, what: &str) -> Res<T> {
        self.fail(format!("{what}: `{}'", remove_eol(&self.line)))
    }

    fn prefix(&self, s: &str) -> bool {
        cstr(&self.line).starts_with(s.as_bytes())
    }

    fn suffix(&self, s: &str) -> bool {
        str_suffix(&self.line, s.as_bytes())
    }

    fn charstrings(&self) -> Option<usize> {
        find(cstr(&self.line), CHARSTRINGS)
    }

    fn subrs(&self) -> bool {
        self.prefix("/Subrs")
    }

    fn end_eexec(&self) -> bool {
        self.suffix("mark currentfile closefile")
    }

    fn getbyte(&mut self) -> Res<i32> {
        let mut c = self.inp.getc();
        if self.pfa {
            return Ok(c);
        }
        if self.block_length == 0 {
            if c != 128 {
                return self.fail("invalid marker");
            }
            c = self.inp.getc();
            if c == 3 {
                while !self.inp.eof {
                    self.inp.getc();
                }
                return Ok(EOF);
            }
            let mut len = 0i64;
            for shift in [0, 8, 16, 24] {
                len |= ((self.inp.getc() & 0xff) as i64) << shift;
            }
            self.block_length = len;
            c = self.inp.getc();
        }
        self.block_length -= 1;
        Ok(c)
    }

    fn edecrypt(&mut self, mut cipher: u8) -> Res<u8> {
        if self.pfa {
            while cipher == 10 || cipher == 13 {
                cipher = self.getbyte()? as u8;
            }
            let lo = self.getbyte()? as u8;
            cipher = ((hexval(cipher) << 4) + hexval(lo)) as u8;
            self.last_hexbyte = cipher;
        }
        let plain = cipher ^ (self.dr >> 8) as u8;
        self.dr = crypt_step(cipher, self.dr);
        Ok(plain)
    }

    fn eencrypt(&mut self, plain: u8) -> u8 {
        let cipher = plain ^ (self.er >> 8) as u8;
        self.er = crypt_step(cipher, self.er);
        cipher
    }

    fn scan_num_at(&self, start: usize) -> Res<(f32, usize)> {
        let mut p = start;
        if self.line.get(p) == Some(&b' ') {
            p += 1;
        }
        let Some(f) = Scanner::new(self.line.get(p..).unwrap_or(&[])).float() else {
            return self.line_fail("a number expected");
        };
        while self
            .line
            .get(p)
            .is_some_and(|&b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            p += 1;
        }
        Ok((f, p))
    }

    fn scan_num(&self, start: usize) -> Res<f32> {
        Ok(self.scan_num_at(start)?.0)
    }

    fn getline(&mut self) -> Res<()> {
        loop {
            if self.inp.eof {
                return self.fail("unexpected end of file");
            }
            self.line.clear();
            self.cslen = 0;
            let mut eexec_scan: i32 = 0;
            let mut c = self.getbyte()?;
            if c == EOF {
                return Ok(());
            }
            while !self.inp.eof {
                if self.in_eexec == 1 {
                    c = self.edecrypt(c as u8)? as i32;
                }
                append_char_to_buf(&mut c, &mut self.line);
                if self.in_eexec == 0 && (0..EEXEC_STR.len() as i32).contains(&eexec_scan) {
                    if self.line.get(eexec_scan as usize) == Some(&EEXEC_STR[eexec_scan as usize]) {
                        eexec_scan += 1;
                    } else {
                        eexec_scan = -1;
                    }
                }
                if c == 10 || (self.pfa && eexec_scan == EEXEC_STR.len() as i32 && c == 32) {
                    break;
                }
                if self.cs
                    && self.cslen == 0
                    && self.line.len() > 4
                    && (self.suffix(" RD ") || self.suffix(" -| "))
                {
                    let mut p = self.line.len() - 5;
                    while self.line[p] != b' ' {
                        if p == 0 {
                            return self.line_fail("a number expected");
                        }
                        p -= 1;
                    }
                    let l = self.scan_num(p + 1)? as i32;
                    self.cslen = l as u16;
                    self.cs_start = self.line.len();
                    for _ in 0..l {
                        let b = self.getbyte()? as u8;
                        let d = self.edecrypt(b)?;
                        self.line.push(d);
                    }
                }
                c = self.getbyte()?;
            }
            append_eol(&mut self.line);
            if self.line.len() < 2 {
                continue;
            }
            if eexec_scan == EEXEC_STR.len() as i32 {
                self.in_eexec = 1;
            }
            return Ok(());
        }
    }

    fn putline(&mut self) {
        if self.line.len() <= 1 {
            return;
        }
        if self.eexec_encrypt {
            for i in 0..self.line.len() {
                let c = self.eencrypt(self.line[i]);
                self.out.push(c);
            }
        } else {
            self.out.extend_from_slice(&self.line);
        }
    }

    fn puts(&mut self, s: &[u8]) {
        self.line.clear();
        self.line.extend_from_slice(s);
        self.putline();
    }

    fn check_block_len(&mut self, decrypt: bool) -> Res<()> {
        if self.block_length == 0 {
            return Ok(());
        }
        let mut c = self.getbyte()?;
        if decrypt {
            c = self.edecrypt(c as u8)? as i32;
        }
        let l = self.block_length;
        if !(l == 0 && (c == 10 || c == 13)) {
            return self.fail(format!("{} bytes more than expected", l + 1));
        }
        Ok(())
    }

    fn start_eexec(&mut self) -> Res<()> {
        self.length1 = self.out.len() - self.save_offset;
        self.save_offset = self.out.len();
        if !self.pfa {
            self.check_block_len(false)?;
        }
        self.line.clear();
        for _ in 0..4 {
            let b = self.getbyte()? as u8;
            self.edecrypt(b)?;
            self.line.push(0);
        }
        self.eexec_encrypt = true;
        self.putline();
        Ok(())
    }

    fn stop_eexec(&mut self) -> Res<()> {
        self.length2 = self.out.len() - self.save_offset;
        self.save_offset = self.out.len();
        self.eexec_encrypt = false;
        if !self.pfa {
            self.check_block_len(true)?;
        } else {
            let b = self.getbyte()? as u8;
            let c = self.edecrypt(b)?;
            if !(c == 10 || c == 13) {
                if self.last_hexbyte == 0 {
                    self.puts(b"00");
                } else {
                    return self.fail("unexpected data after eexec");
                }
            }
        }
        self.cs = false;
        self.in_eexec = 2;
        Ok(())
    }

    fn modify_fm(&mut self) -> Res<()> {
        let line = cstr(&self.line).to_vec();
        let Some(open) = line
            .iter()
            .position(|&b| b == b'[')
            .or_else(|| line.iter().position(|&b| b == b'{'))
        else {
            return self.line_fail("FontMatrix: an array expected");
        };
        let close_ch = if line[open] == b'[' { b']' } else { b'}' };
        let mut a = [0f32; 6];
        let mut p = open + 1;
        for x in a.iter_mut() {
            let (v, q) = self.scan_num_at(p)?;
            *x = v;
            p = q;
        }
        if self.slant != 0 {
            let s = self.slant as f64 * 1e-3;
            a[0] = (a[0] as f64 + a[1] as f64 * s) as f32;
            a[2] = (a[2] as f64 + a[3] as f64 * s) as f32;
            a[4] = (a[4] as f64 + a[5] as f64 * s) as f32;
        }
        if self.extend != 0 {
            let e = self.extend as f64 * 1e-3;
            for i in [0, 2, 4] {
                a[i] = (a[i] as f64 * e) as f32;
            }
        }
        let Some(close) = line[p..].iter().position(|&b| b == close_ch).map(|i| i + p) else {
            return self.line_fail(&format!(
                "FontMatrix: cannot find the corresponding character to '{}'",
                line[open] as char
            ));
        };
        let mut new = line[..=open].to_vec();
        for x in a {
            new.extend_from_slice(fmt_g(x as f64).as_bytes());
            new.push(b' ');
        }
        new.extend_from_slice(&line[close..]);
        self.line = new;
        eol(&mut self.line, 0);
        Ok(())
    }

    fn modify_italic(&mut self) -> Res<()> {
        if self.slant == 0 {
            return Ok(());
        }
        let line = cstr(&self.line).to_vec();
        let Some(sp) = line.iter().position(|&b| b == b' ') else {
            return self.line_fail("a number expected");
        };
        let (a, r) = self.scan_num_at(sp + 1)?;
        let a = (a as f64 - (self.slant as f64 * 1e-3).atan() * (180.0 / std::f64::consts::PI)) as f32;
        let mut new = line[..=sp].to_vec();
        new.extend_from_slice(fmt_g(a as f64).as_bytes());
        new.extend_from_slice(&line[r..]);
        self.line = new;
        eol(&mut self.line, 0);
        self.dims[3] = Some((a as f64).round() as i32);
        Ok(())
    }

    fn scan_keys(&mut self) -> Res<()> {
        if self.extend != 0 || self.slant != 0 {
            if self.prefix("/FontMatrix") {
                return self.modify_fm();
            }
            if self.prefix("/ItalicAngle") {
                return self.modify_italic();
            }
        }
        if self.prefix("/FontType") {
            let i = self.scan_num("/FontType".len())? as i32;
            if i != 1 {
                return self.fail(format!("Type{i} fonts unsupported by pdfTeX"));
            }
            return Ok(());
        }
        let line = cstr(&self.line);
        let Some(&(k, t1name)) = FONT_KEYS.iter().find(|(_, n)| line[1..].starts_with(n.as_bytes())) else {
            return Ok(());
        };
        let mut p = t1name.len() + 1;
        if self.line.get(p) == Some(&b' ') {
            p += 1;
        }
        if k == FONTNAME_CODE {
            if self.line.get(p) != Some(&b'/') {
                return self.line_fail("a name expected");
            }
            p += 1;
            let r = p;
            while !matches!(self.line.get(p), Some(b' ') | Some(10) | None) {
                p += 1;
            }
            let mut name = lossy(&self.line[r..p]);
            if self.slant != 0 {
                name.push_str(&format!("-Slant_{}", self.slant));
            }
            if self.extend != 0 {
                name.push_str(&format!("-Extend_{}", self.extend));
            }
            self.fontname = name;
            if self.subset {
                self.fontname_offset = Some(self.out.len() + r);
                let rest = cstr(&self.line[p..]).to_vec();
                self.line.truncate(r);
                self.line.extend_from_slice(b"ABCDEF+");
                self.line.extend_from_slice(self.fontname.as_bytes());
                self.line.extend_from_slice(&rest);
                eol(&mut self.line, r);
            }
            return Ok(());
        }
        if (k == STEMV_CODE || k == FONTBBOX1_CODE) && matches!(self.line.get(p), Some(b'[') | Some(b'{')) {
            p += 1;
        }
        if k == FONTBBOX1_CODE {
            for i in 0..4 {
                let (v, r) = self.scan_num_at(p)?;
                self.dims[k + i] = Some(v as i32);
                p = r;
            }
            return Ok(());
        }
        self.dims[k] = Some(self.scan_num(p)? as i32);
        Ok(())
    }

    fn scan_param(&mut self) -> Res<()> {
        if !self.scan || self.line.first() != Some(&b'/') {
            return Ok(());
        }
        if self.prefix("/lenIV") {
            self.len_iv = self.scan_num("/lenIV".len())? as i32 as i16 as i32;
            if self.len_iv < 0 {
                return self.fail("negative value of lenIV is not supported");
            }
            return Ok(());
        }
        self.scan_keys()
    }

    fn builtin_enc(&mut self) -> Res<Vec<Option<String>>> {
        let mut names: Vec<Option<String>> = vec![None; 256];
        if self.suffix("def") {
            let tok = Scanner::new(&self.line["/Encoding".len()..]).word().map(lossy);
            if tok.as_deref() == Some("StandardEncoding") {
                self.encoding = Encoding::Standard;
                for (slot, &n) in names.iter_mut().zip(STANDARD_GLYPH_NAMES.iter()) {
                    if n != NOTDEF {
                        *slot = Some(n.to_string());
                    }
                }
                return Ok(names);
            }
            return self.fail(format!(
                "cannot subset font (unknown predefined encoding `{}')",
                tok.unwrap_or_default()
            ));
        }
        self.encoding = Encoding::Builtin;
        let at = |line: &[u8], k: usize| line.get(k).copied().unwrap_or(10);
        if self.prefix("/Encoding [") || self.prefix("/Encoding[") {
            let mut r = self.line.iter().position(|&b| b == b'[').unwrap() + 1;
            if at(&self.line, r) == b' ' {
                r += 1;
            }
            let mut counter = 0usize;
            loop {
                while at(&self.line, r) == b'/' {
                    r += 1;
                    let start = r;
                    while !matches!(at(&self.line, r), b' ' | 10 | b']' | b'/') {
                        r += 1;
                    }
                    let glyph = lossy(&self.line[start..r]);
                    if at(&self.line, r) == b' ' {
                        r += 1;
                    }
                    if counter > 255 {
                        return self.fail("encoding vector contains more than 256 names");
                    }
                    if glyph != NOTDEF {
                        names[counter] = Some(glyph);
                    }
                    counter += 1;
                }
                let c = at(&self.line, r);
                if c != 10 && c != b'%' {
                    let rest = &self.line[r..];
                    if rest.starts_with(b"] def") || rest.starts_with(b"] readonly def") {
                        break;
                    }
                    let msg = format!(
                        "a name or `] def' or `] readonly def' expected: `{}'",
                        remove_eol(&self.line)
                    );
                    return self.fail(msg);
                }
                self.getline()?;
                r = 0;
            }
            return Ok(names);
        }
        let valid = |c: i64| (0..256).contains(&c);
        let mut p = self.line.iter().position(|&b| b == 10).unwrap_or(self.line.len());
        loop {
            if at(&self.line, p) == 10 {
                self.getline()?;
                p = 0;
            }
            let rest = cstr(self.line.get(p..).unwrap_or(&[]));

            let mut sc = Scanner::new(rest);
            let dup_put = if sc.lit("dup") {
                sc.ws();
                sc.int().and_then(|i| sc.word().map(|w| (i, w.to_vec())))
            } else {
                None
            };
            if let Some((i, tok)) = dup_put.filter(|(i, t)| t[0] == b'/' && valid(*i)) {
                if &tok[1..] != NOTDEF.as_bytes() {
                    names[i as usize] = Some(lossy(&tok[1..]));
                }
                let Some(k) = find(rest, b" put") else {
                    return self.fail("invalid pfb, no put found in dup");
                };
                p += k + 4;
                if at(&self.line, p) == b' ' {
                    p += 1;
                }
                continue;
            }

            let mut sc = Scanner::new(rest);
            let dup_get = (|| {
                if !sc.lit("dup") {
                    return None;
                }
                sc.ws();
                if !sc.lit("dup") {
                    return None;
                }
                let b = sc.int()?;
                sc.ws();
                if !sc.lit("exch") {
                    return None;
                }
                let a = sc.int()?;
                Some((a, b))
            })();
            if let Some((a, b)) = dup_get.filter(|&(a, b)| valid(a) && valid(b)) {
                names[b as usize] = names[a as usize].clone();
                let Some(k) = find(rest, b" get put") else {
                    return self.fail("invalid pfb, no get put found in dup dup");
                };
                p += k + 8;
                if at(&self.line, p) == b' ' {
                    p += 1;
                }
                continue;
            }

            let mut sc = Scanner::new(rest);
            let dup_interval = (|| {
                if !sc.lit("dup") {
                    return None;
                }
                sc.ws();
                if !sc.lit("dup") {
                    return None;
                }
                let a = sc.int()?;
                let c = sc.int()?;
                sc.ws();
                if !sc.lit("getinterval") {
                    return None;
                }
                let b = sc.int()?;
                Some((a, c, b))
            })();
            if let Some((a, c, b)) = dup_interval.filter(|&(a, c, b)| valid(a) && valid(b) && valid(c)) {
                for i in 0..c {
                    let (from, to) = ((a + i) as usize, (b + i) as usize);
                    if from < 256 && to < 256 {
                        names[to] = names[from].clone();
                    }
                }
                let Some(k) = find(rest, b" putinterval") else {
                    return self.fail("invalid pfb, no putinterval found in dup dup");
                };
                p += k + 12;
                if at(&self.line, p) == b' ' {
                    p += 1;
                }
                continue;
            }

            if (p == 0 || self.line[p - 1] == b' ') && rest == b"def\n" {
                return Ok(names);
            }
            while !matches!(at(&self.line, p), b' ' | 10) {
                p += 1;
            }
            if at(&self.line, p) == b' ' {
                p += 1;
            }
        }
    }

    fn include(&mut self) -> Res<()> {
        loop {
            self.getline()?;
            self.scan_param()?;
            self.putline();
            if self.in_eexec != 0 {
                break;
            }
        }
        self.start_eexec()?;
        loop {
            self.getline()?;
            self.scan_param()?;
            self.putline();
            if self.charstrings().is_some() || self.subrs() {
                break;
            }
        }
        self.cs = true;
        loop {
            self.getline()?;
            self.putline();
            if self.end_eexec() {
                break;
            }
        }
        self.stop_eexec()
    }

    fn cs_store(&mut self, is_subr: bool) -> Res<()> {
        let sp = self.line.iter().position(|&b| b == b' ').unwrap_or(self.line.len());
        let name = &self.line[..sp];
        let mut entry_name = String::new();
        if is_subr {
            let subr = self.scan_num(sp + 1)? as i32;
            self.check_subr(subr)?;
        } else {
            if self.cs_tab.len() + 1 > self.cs_size.max(0) as usize {
                return self.fail(format!(
                    "CharStrings dict: more entries than dict size ({})",
                    self.cs_size
                ));
            }
            entry_name = lossy(name.get(1..).unwrap_or(&[]));
        }
        let cs_end = self.cs_start + self.cslen as usize;
        let mut data = self.line[self.cs_start - 4..cs_end.min(self.line.len())].to_vec();
        let tail = self.line.get(cs_end..).unwrap_or(&[]);
        let tail_len = tail.iter().position(|&b| b == 10).unwrap_or(tail.len());
        data.extend_from_slice(&tail[..tail_len]);
        data.push(10);
        let entry = CsEntry { name: entry_name, data, cslen: self.cslen, used: false, valid: true };
        if is_subr {
            if self.cs_token_pair.is_none() {
                self.cs_token_pair = CS_TOKEN_PAIRS
                    .iter()
                    .find(|(b, e)| entry.data.starts_with(b.as_bytes()) && str_suffix(&entry.data, e.as_bytes()))
                    .copied();
            }
            let subr = self.scan_num(sp + 1)? as i32 as usize;
            self.subr_tab.as_mut().unwrap()[subr] = entry;
        } else {
            self.cs_tab.push(entry);
        }
        Ok(())
    }

    fn check_subr(&self, subr: i32) -> Res<()> {
        if subr >= self.subr_size || subr < 0 || self.subr_tab.is_none() {
            return self.fail(format!("Subrs array: entry index out of range ({subr})"));
        }
        Ok(())
    }

    fn cs_fail<T>(&self, cs_name: Option<&str>, subr: i32, msg: String) -> Res<T> {
        match cs_name {
            None => self.fail(format!("Subr ({subr}): {msg}")),
            Some(n) => self.fail(format!("CharString (/{n}): {msg}")),
        }
    }

    fn stack_error<T>(&self, n: i64) -> Res<T> {
        self.fail(format!(
            "CharString: invalid access ({}) to stack ({} entries)",
            n,
            self.cc_stack.len()
        ))
    }

    fn cc_pop(&mut self, n: i64) -> Res<()> {
        if n < 0 || (self.cc_stack.len() as i64) < n {
            return self.stack_error(n);
        }
        let len = self.cc_stack.len() - n as usize;
        self.cc_stack.truncate(len);
        Ok(())
    }

    fn cc_get(&self, n: i64) -> Res<i32> {
        let len = self.cc_stack.len() as i64;
        let idx = if n < 0 { len + n } else { n };
        if idx < 0 || idx >= len {
            return self.stack_error(n);
        }
        Ok(self.cc_stack[idx as usize])
    }

    fn append_cs_return(entry: &mut CsEntry) {
        let cslen = entry.cslen as usize;
        let mut cr = CS_KEY;
        let mut plain: Vec<u8> = entry.data[4..4 + cslen].iter().map(|&b| cdecrypt(b, &mut cr)).collect();
        plain.push(CS_RETURN);
        let mut cr = CS_KEY;
        let mut data = entry.data[..4].to_vec();
        data.extend(plain.iter().map(|&b| cencrypt(b, &mut cr)));
        data.extend_from_slice(&entry.data[4 + cslen..]);
        entry.data = data;
        entry.cslen += 1;
    }

    fn mark_cs(&mut self, cs_name: &str) -> Res<()> {
        self.cs_mark(Some(cs_name), 0)
    }

    fn cs_mark(&mut self, cs_name: Option<&str>, subr: i32) -> Res<()> {
        let idx = match cs_name {
            None => {
                self.check_subr(subr)?;
                subr as usize
            }
            Some(name) => match self.cs_notdef.filter(|_| name == NOTDEF) {
                Some(i) => i,
                None => {
                    let Some(i) = self.cs_tab.iter().position(|e| e.name == name) else {
                        self.warnings.push(format!("glyph `{name}' undefined"));
                        return Ok(());
                    };
                    if self.cs_tab[i].name == NOTDEF {
                        self.cs_notdef = Some(i);
                    }
                    i
                }
            },
        };
        let entry = match cs_name {
            None => &mut self.subr_tab.as_mut().unwrap()[idx],
            Some(_) => &mut self.cs_tab[idx],
        };
        if !entry.valid || (entry.used && cs_name.is_some()) {
            return Ok(());
        }
        entry.used = true;
        let mut cr = CS_KEY;
        let plain: Vec<u8> = entry.data[4..].iter().map(|&b| cdecrypt(b, &mut cr)).collect();
        let mut cs_len = entry.cslen as i64 - self.len_iv as i64;
        let mut pos = self.len_iv.max(0) as usize;
        let mut last_cmd = 0usize;
        macro_rules! next {
            () => {{
                let Some(&b) = plain.get(pos) else {
                    return self.cs_fail(cs_name, subr, "unexpected end of charstring".into());
                };
                pos += 1;
                b
            }};
        }
        while cs_len > 0 {
            cs_len -= 1;
            let mut b = next!() as usize;
            if b >= 32 {
                let a: i32 = if b <= 246 {
                    b as i32 - 139
                } else if b <= 250 {
                    cs_len -= 1;
                    (((b - 247) << 8) + 108) as i32 + next!() as i32
                } else if b <= 254 {
                    cs_len -= 1;
                    -(((b - 251) << 8) as i32) - 108 - next!() as i32
                } else {
                    cs_len -= 4;
                    i32::from_be_bytes([next!(), next!(), next!(), next!()])
                };
                self.cc_stack.push(a);
                continue;
            }
            if b == CS_ESCAPE {
                b = next!() as usize + CS_1BYTE_MAX;
                cs_len -= 1;
            }
            if b >= CS_MAX {
                return self.cs_fail(cs_name, subr, format!("command value out of range: {b}"));
            }
            let Some(cc) = cc_entry(b) else {
                return self.cs_fail(cs_name, subr, format!("command not valid: {b}"));
            };
            if cc.bottom {
                let n = self.cc_stack.len();
                if n < cc.nargs {
                    return self.cs_fail(
                        cs_name,
                        subr,
                        format!("less arguments on stack ({n}) than required ({})", cc.nargs),
                    );
                } else if n > cc.nargs {
                    return self.cs_fail(
                        cs_name,
                        subr,
                        format!("more arguments on stack ({n}) than required ({})", cc.nargs),
                    );
                }
            }
            last_cmd = b;
            match b {
                CS_CALLSUBR => {
                    let a1 = self.cc_get(-1)?;
                    self.cc_pop(1)?;
                    self.cs_mark(None, a1)?;
                    if !self.subr_tab.as_ref().unwrap()[a1 as usize].valid {
                        return self.cs_fail(cs_name, subr, format!("cannot call subr ({a1})"));
                    }
                }
                CS_DIV => {
                    self.cc_pop(2)?;
                    self.cc_stack.push(0);
                }
                CS_CALLOTHERSUBR => {
                    if self.cc_get(-1)? == 3 {
                        self.last_arg_othersubr3 = self.cc_get(-3)?;
                    }
                    let a1 = self.cc_get(-2)? as i64 + 2;
                    self.cc_pop(a1)?;
                }
                CS_POP => self.cc_stack.push(self.last_arg_othersubr3),
                CS_SEAC => {
                    let a1 = self.cc_get(3)?;
                    let a2 = self.cc_get(4)?;
                    self.cc_stack.clear();
                    let std_name = |c: i32| STANDARD_GLYPH_NAMES.get(c as usize).filter(|_| c >= 0).copied();
                    let (Some(n1), Some(n2)) = (std_name(a1), std_name(a2)) else {
                        return self.cs_fail(cs_name, subr, format!("invalid seac codes ({a1}, {a2})"));
                    };
                    self.mark_cs(n1)?;
                    self.mark_cs(n2)?;
                    self.gl.insert(n1.to_string());
                    self.gl.insert(n2.to_string());
                }
                _ => {
                    if cc.clear {
                        self.cc_stack.clear();
                    }
                }
            }
        }
        if cs_name.is_none() && last_cmd != CS_RETURN as usize {
            self.warnings.push(format!(
                "last command in subr `{subr}' is not a RETURN; I will add it now but please consider fixing the font"
            ));
            Self::append_cs_return(&mut self.subr_tab.as_mut().unwrap()[idx]);
        }
        Ok(())
    }

    fn subset_ascii_part(&mut self, used_chars: &BTreeSet<u8>, used_tags: &mut HashSet<String>) -> Res<Vec<Option<String>>> {
        self.getline()?;
        while !self.prefix("/Encoding") {
            self.scan_param()?;
            let l = cstr(&self.line);
            let unique_id_def = self.prefix("/UniqueID") && l.len() >= 4 && l[l.len() - 4..].starts_with(b"def");
            if !unique_id_def {
                self.putline();
            }
            self.getline()?;
        }
        let names = self.builtin_enc()?;
        for &c in used_chars {
            let g = names[c as usize].clone().unwrap_or_else(|| NOTDEF.to_string());
            self.gl.insert(g);
        }
        let (tag, warning) = make_subset_tag(&self.gl, &self.fontname, used_tags);
        self.warnings.extend(warning);
        let Some(off) = self.fontname_offset else {
            return self.fail("no /FontName found in the font");
        };
        self.out[off..off + 6].copy_from_slice(tag.as_bytes());
        self.subset_tag = Some(tag);

        if self.encoding == Encoding::Standard {
            self.puts(b"/Encoding StandardEncoding def\n");
        } else {
            self.puts(b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\n");
            let mut j = 0;
            let gl: Vec<String> = self.gl.iter().cloned().collect();
            for g in gl {
                if let Some(code) = names.iter().position(|n| n.as_deref() == Some(g.as_str())) {
                    self.puts(format!("dup {code} /{g} put\n").as_bytes());
                    j += 1;
                }
            }
            if j == 0 {
                self.puts(b"dup 0 /.notdef put\n");
            }
            self.puts(b"readonly def\n");
        }
        loop {
            self.getline()?;
            self.scan_param()?;
            if !self.prefix("/UniqueID") {
                self.putline();
            }
            if self.in_eexec != 0 {
                break;
            }
        }
        Ok(names)
    }

    fn read_subrs(&mut self) -> Res<()> {
        self.getline()?;
        while !(self.charstrings().is_some() || self.subrs()) {
            self.scan_param()?;
            if !self.prefix("/UniqueID") {
                self.putline();
            }
            self.getline()?;
        }
        loop {
            self.cs = true;
            self.scan = false;
            if !self.subrs() {
                return Ok(());
            }
            self.subr_size_pos = "/Subrs".len() + 1;
            self.subr_size = self.scan_num(self.subr_size_pos)? as i32;
            if self.subr_size == 0 {
                while self.charstrings().is_none() {
                    self.getline()?;
                }
                return Ok(());
            }
            if self.subr_size < 0 {
                return self.line_fail("invalid Subrs array size");
            }
            self.subr_tab = Some(vec![CsEntry::default(); self.subr_size as usize]);
            self.subr_array_start = cstr(&self.line).to_vec();
            self.getline()?;
            while self.cslen != 0 {
                self.cs_store(true)?;
                self.getline()?;
            }
            for e in self.subr_tab.as_mut().unwrap().iter_mut().take(4) {
                e.used = true;
            }
            let mut end = Vec::new();
            let mut i = 0;
            while i < POST_SUBRS_SCAN {
                if self.charstrings().is_some() {
                    break;
                }
                end.extend_from_slice(cstr(&self.line));
                self.getline()?;
                i += 1;
            }
            self.subr_array_end = end;
            if i < POST_SUBRS_SCAN {
                return Ok(());
            }
            self.subr_tab = None;
            self.subr_array_start.clear();
            self.subr_array_end.clear();
            self.cs_tab.clear();
            self.cs_size = 0;
            self.cs_size_pos = 0;
            self.cs_token_pair = None;
            self.subr_max = 0;
            self.subr_size = 0;
            self.subr_size_pos = 0;
            self.cs = false;
            self.synthetic = true;
            while !(self.charstrings().is_some() || self.subrs()) {
                self.getline()?;
            }
        }
    }

    fn flush_cs(&mut self, is_subr: bool) -> Res<()> {
        let (start_line, line_end, size_pos, count) = if is_subr {
            (
                std::mem::take(&mut self.subr_array_start),
                std::mem::take(&mut self.subr_array_end),
                self.subr_size_pos,
                (self.subr_max + 1) as u32,
            )
        } else {
            let count = self.cs_tab.iter().filter(|e| e.used).count() as u32;
            (
                std::mem::take(&mut self.cs_dict_start),
                std::mem::take(&mut self.cs_dict_end),
                self.cs_size_pos,
                count,
            )
        };
        let size_pos = size_pos.min(start_line.len());
        let mut p = size_pos;
        while start_line.get(p).is_some_and(u8::is_ascii_digit) {
            p += 1;
        }
        self.line = start_line[..size_pos].to_vec();
        self.line.extend_from_slice(count.to_string().as_bytes());
        self.line.extend_from_slice(&start_line[p..]);
        eol(&mut self.line, 0);
        self.putline();

        let tab = if is_subr {
            let mut t = self.subr_tab.take().unwrap_or_default();
            t.truncate(count as usize);
            t
        } else {
            std::mem::take(&mut self.cs_tab)
        };
        let mut return_cs = Vec::new();
        if is_subr {
            let mut cr = CS_KEY;
            for _ in 0..self.len_iv {
                return_cs.push(cencrypt(0, &mut cr));
            }
            return_cs.push(cencrypt(CS_RETURN, &mut cr));
        }
        let pair = self.cs_token_pair.unwrap_or((" RD", "NP"));
        for (i, e) in tab.iter().enumerate() {
            if e.used {
                self.line = if is_subr {
                    format!("dup {i} {}", e.cslen).into_bytes()
                } else {
                    format!("/{} {}", e.name, e.cslen).into_bytes()
                };
                self.line.extend_from_slice(&e.data);
                self.putline();
            } else if is_subr {
                self.line = format!("dup {i} {}{} ", return_cs.len(), pair.0).into_bytes();
                self.line.extend_from_slice(&return_cs);
                self.putline();
                self.line = format!(" {}", pair.1).into_bytes();
                eol(&mut self.line, 0);
                self.putline();
            }
        }
        self.line = cstr(&line_end).to_vec();
        eol(&mut self.line, 0);
        self.putline();
        Ok(())
    }

    fn mark_glyphs(&mut self) -> Res<()> {
        if self.synthetic || self.all_glyphs {
            for e in self.cs_tab.iter_mut().filter(|e| e.valid) {
                e.used = true;
            }
            if let Some(t) = self.subr_tab.as_mut() {
                for e in t.iter_mut().filter(|e| e.valid) {
                    e.used = true;
                }
                self.subr_max = self.subr_size - 1;
            }
            return Ok(());
        }
        self.mark_cs(NOTDEF)?;
        let mut cur: Option<String> = None;
        loop {
            let next = match &cur {
                None => self.gl.iter().next(),
                Some(c) => self.gl.range::<String, _>((Bound::Excluded(c), Bound::Unbounded)).next(),
            };
            let Some(g) = next.cloned() else { break };
            self.mark_cs(&g)?;
            cur = Some(g);
        }
        if let Some(t) = &self.subr_tab {
            self.subr_max = t.iter().rposition(|e| e.used).map_or(-1, |i| i as i32);
        }
        Ok(())
    }

    fn check_unusual_charstring(&mut self) -> Res<()> {
        let at = self.charstrings().unwrap() + CHARSTRINGS.len();
        if Scanner::new(&self.line[at..]).int().is_some() {
            return Ok(());
        }
        let mut buf = cstr(&self.line).to_vec();
        if let Some(last) = buf.last_mut() {
            *last = b' ';
        }
        self.getline()?;
        buf.extend_from_slice(cstr(&self.line));
        self.line = buf;
        eol(&mut self.line, 0);
        Ok(())
    }

    fn subset_charstrings(&mut self) -> Res<()> {
        self.check_unusual_charstring()?;
        self.cs_size_pos = self.charstrings().unwrap() + CHARSTRINGS.len() + 1;
        self.cs_size = self.scan_num(self.cs_size_pos)? as i32;
        self.cs_tab = Vec::new();
        self.cs_notdef = None;
        self.cs_dict_start = cstr(&self.line).to_vec();
        self.getline()?;
        while self.cslen != 0 {
            self.cs_store(false)?;
            self.getline()?;
        }
        self.cs_dict_end = cstr(&self.line).to_vec();
        self.mark_glyphs()?;
        if self.subr_tab.is_some() {
            if self.cs_token_pair.is_none() {
                return self.fail("This Type 1 font uses mismatched subroutine begin/end token pairs.");
            }
            self.flush_cs(true)?;
        }
        self.flush_cs(false)
    }

    fn subset_end(&mut self) -> Res<()> {
        if self.synthetic {
            while self.line_contains("definefont").is_none() {
                self.getline()?;
                self.putline();
            }
            while !self.end_eexec() {
                self.getline()?;
            }
            self.putline();
        } else {
            while !self.end_eexec() {
                self.getline()?;
                self.putline();
            }
        }
        self.stop_eexec()
    }

    fn line_contains(&self, s: &str) -> Option<usize> {
        find(cstr(&self.line), s.as_bytes())
    }
}

/// Embeds (`subset == false`) or subsets a Type 1 font exactly as pdfTeX's
/// `writet1` does.
pub fn write_t1(req: T1Request) -> Result<T1Output, String> {
    let T1Request {
        font_file,
        file_name,
        subset,
        slant,
        extend,
        fontname,
        glyphs,
        used_chars,
        all_glyphs,
        used_tags,
    } = req;
    let mut t = T1 {
        inp: Input { data: font_file, pos: 0, eof: false },
        file_name,
        slant,
        extend,
        subset,
        all_glyphs,
        fontname,
        gl: glyphs,
        dims: [None; 10],
        warnings: Vec::new(),
        out: Vec::with_capacity(font_file.len()),
        save_offset: 0,
        length1: 0,
        length2: 0,
        fontname_offset: None,
        pfa: font_file.first() != Some(&128),
        block_length: 0,
        dr: EEXEC_KEY,
        er: EEXEC_KEY,
        in_eexec: 0,
        cs: false,
        scan: true,
        synthetic: false,
        eexec_encrypt: false,
        len_iv: 4,
        last_hexbyte: 0,
        encoding: Encoding::Builtin,
        line: Vec::new(),
        cslen: 0,
        cs_start: 0,
        cs_tab: Vec::new(),
        cs_size: 0,
        cs_size_pos: 0,
        cs_dict_start: Vec::new(),
        cs_dict_end: Vec::new(),
        cs_notdef: None,
        cs_token_pair: None,
        subr_tab: None,
        subr_size: 0,
        subr_size_pos: 0,
        subr_max: 0,
        subr_array_start: Vec::new(),
        subr_array_end: Vec::new(),
        cc_stack: Vec::new(),
        last_arg_othersubr3: 3,
        subset_tag: None,
    };
    let builtin = if subset {
        let names = t.subset_ascii_part(&used_chars, used_tags)?;
        t.start_eexec()?;
        t.read_subrs()?;
        t.subset_charstrings()?;
        t.subset_end()?;
        Some(names)
    } else {
        t.include()?;
        None
    };
    let d = t.dims;
    Ok(T1Output {
        length1: t.length1,
        length2: t.length2,
        length3: 0,
        data: t.out,
        fontname: t.fontname,
        subset_tag: t.subset_tag,
        dims: FontDims {
            ascent: d[0],
            capheight: d[1],
            descent: d[2],
            italic_angle: d[3],
            stemv: d[4],
            xheight: d[5],
            fontbbox: [d[6], d[7], d[8], d[9]],
        },
        glyphs: t.gl,
        builtin_glyph_names: builtin,
        warnings: t.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMR10: &str = "/usr/local/texlive/2023/texmf-dist/fonts/type1/public/amsfonts/cm/cmr10.pfb";
    const T1_ENC: &str = "/usr/local/texlive/2023/texmf-dist/fonts/enc/dvips/cm-super/cm-super-t1.enc";

    fn read(path: &str) -> Option<Vec<u8>> {
        let bytes = std::fs::read(path).ok();
        if bytes.is_none() {
            eprintln!("skipping: {path} not found");
        }
        bytes
    }

    fn subset(font: &[u8], glyphs: &[&str], slant: i32, extend: i32, tags: &mut HashSet<String>) -> T1Output {
        write_t1(T1Request {
            font_file: font,
            file_name: "cmr10.pfb",
            subset: true,
            slant,
            extend,
            fontname: "CMR10".into(),
            glyphs: glyphs.iter().map(|g| g.to_string()).collect(),
            used_chars: BTreeSet::new(),
            all_glyphs: false,
            used_tags: tags,
        })
        .unwrap()
    }

    fn decrypt_eexec(out: &T1Output) -> Vec<u8> {
        let mut r = EEXEC_KEY;
        let enc = &out.data[out.length1..out.length1 + out.length2];
        enc.iter().map(|&b| cdecrypt(b, &mut r)).skip(4).collect()
    }

    fn charstring_names(plain: &[u8]) -> Vec<String> {
        let start = find(plain, b"/CharStrings").unwrap();
        let header = &plain[start..];
        let declared: usize = std::str::from_utf8(&header[13..header.iter().position(|&b| b == b' ').unwrap_or(0).max(13) + 8])
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let mut names = Vec::new();
        let mut rest = &header[header.iter().position(|&b| b == b'\n').unwrap() + 1..];
        while rest.first() == Some(&b'/') {
            let sp = rest.iter().position(|&b| b == b' ').unwrap();
            names.push(lossy(&rest[1..sp]));
            let after = &rest[sp + 1..];
            let sp2 = after.iter().position(|&b| b == b' ').unwrap();
            let len: usize = std::str::from_utf8(&after[..sp2]).unwrap().parse().unwrap();
            let tail = &after[sp2 + 4 + len..];
            rest = &tail[tail.iter().position(|&b| b == b'\n').unwrap() + 1..];
        }
        assert_eq!(declared, names.len());
        names
    }

    #[test]
    fn subset_cmr10() {
        let Some(font) = read(CMR10) else { return };
        let mut tags = HashSet::new();
        let out = subset(&font, &["A", "B", "b", "one"], 0, 0, &mut tags);
        assert_eq!(out.length1 + out.length2 + out.length3, out.data.len());
        assert_eq!(out.length3, 0);
        let tag = out.subset_tag.clone().unwrap();
        assert!(tag.len() == 6 && tag.bytes().all(|b| b.is_ascii_uppercase()));
        assert!(find(&out.data[..out.length1], format!("/FontName /{tag}+CMR10 def").as_bytes()).is_some());
        assert_eq!(out.fontname, "CMR10");
        assert!(tags.contains(&tag));
        let plain = decrypt_eexec(&out);
        let mut names = charstring_names(&plain);
        names.sort();
        assert_eq!(names, [".notdef", "A", "B", "b", "one"]);
        assert!(plain.ends_with(b"mark currentfile closefile\n"));
        assert_eq!(out.dims.fontbbox, [Some(-40), Some(-250), Some(1009), Some(750)]);
        assert_eq!(out.dims.italic_angle, Some(0));
        assert_eq!(out.dims.stemv, Some(69));
        let builtin = out.builtin_glyph_names.unwrap();
        assert_eq!(builtin.len(), 256);
        assert_eq!(builtin[65].as_deref(), Some("A"));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    }

    #[test]
    fn matches_pdftex_reference() {
        let (Some(font), Some(reference)) = (read(CMR10), std::fs::read("/tmp/t1cmp/ref.bin").ok()) else {
            eprintln!("skipping: no pdfTeX reference stream");
            return;
        };
        let out = subset(&font, &["A", "B", "b", "one"], 0, 0, &mut HashSet::new());
        assert_eq!(out.data, reference);
    }

    #[test]
    fn undefined_glyph_warning() {
        let Some(font) = read(CMR10) else { return };
        let out = subset(&font, &["A", "nosuchglyph"], 0, 0, &mut HashSet::new());
        assert_eq!(out.warnings, ["glyph `nosuchglyph' undefined"]);
        let names = charstring_names(&decrypt_eexec(&out));
        assert_eq!(names.len(), 2);
    }

    #[test]
    fn seac_marks_base_and_accent() {
        let Some(font) = read("/usr/local/texlive/2023/texmf-dist/fonts/type1/public/txfontsb/FreeSerifb.pfb") else { return };
        let out = subset(&font, &["Aacute"], 0, 0, &mut HashSet::new());
        let expected: BTreeSet<String> = ["A", "Aacute", "acute"].iter().map(|s| s.to_string()).collect();
        assert_eq!(out.glyphs, expected);
        let mut names = charstring_names(&decrypt_eexec(&out));
        names.sort();
        assert_eq!(names, [".notdef", "A", "Aacute", "acute"]);
        assert_eq!(out.length1 + out.length2, out.data.len());
    }

    #[test]
    fn slant_and_extend_rewrite_header() {
        let Some(font) = read(CMR10) else { return };
        let out = subset(&font, &["a", "one"], 167, 900, &mut HashSet::new());
        assert_eq!(out.fontname, "CMR10-Slant_167-Extend_900");
        let head = lossy(&out.data[..out.length1]);
        assert!(head.contains("+CMR10-Slant_167-Extend_900 def"), "{head}");
        assert!(head.contains("/FontMatrix [0.0009 0 0.0001503 0.001 0 0 ]readonly def"), "{head}");
        assert!(head.contains("/ItalicAngle -9.4809 def"), "{head}");
        if let Ok(reference) = std::fs::read("/tmp/t1cmp/slant.bin") {
            assert_eq!(out.data, reference);
        }
        assert_eq!(out.dims.italic_angle, Some(-9));
    }

    #[test]
    fn include_whole_font() {
        let Some(font) = read(CMR10) else { return };
        let out = write_t1(T1Request {
            font_file: &font,
            file_name: "cmr10.pfb",
            subset: false,
            slant: 0,
            extend: 0,
            fontname: "CMR10".into(),
            glyphs: BTreeSet::new(),
            used_chars: BTreeSet::new(),
            all_glyphs: false,
            used_tags: &mut HashSet::new(),
        })
        .unwrap();
        assert!(out.subset_tag.is_none());
        assert_eq!(out.length1 + out.length2, out.data.len());
        assert_eq!(charstring_names(&decrypt_eexec(&out)).len(), 132);
        if let Ok(reference) = std::fs::read("/tmp/t1cmp/full.bin") {
            assert_eq!(out.data, reference);
        }
    }

    #[test]
    fn enc_file() {
        let Some(bytes) = read(T1_ENC) else { return };
        let names = load_enc_file(&bytes, "cm-super-t1.enc").unwrap();
        assert_eq!(names.len(), 256);
        assert_eq!(names[65], "A");
        assert_eq!(names[0], "grave");
        let names = load_enc_file(b"/E [/a /.notdef\n% c\n/b] def\n", "x.enc").unwrap();
        assert_eq!((names[0].as_str(), names[1].as_str(), names[2].as_str(), names[3].as_str()), ("a", ".notdef", "b", ".notdef"));
    }

    #[test]
    fn g_format() {
        assert_eq!(fmt_g(0.001f32 as f64), "0.001");
        assert_eq!(fmt_g(1e-5), "1e-05");
        assert_eq!(fmt_g(123456789.0), "1.23457e+08");
        assert_eq!(fmt_g(-14.04f32 as f64), "-14.04");
    }
}
