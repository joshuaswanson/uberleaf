use md5::{Digest, Md5};

use crate::pdftex::{Tex, POOLSIZE};

/// State kept by the routines pdfTeX expects from TeX Live's C library.
#[derive(Clone, Default)]
pub struct ExtState {
    pub start_time: i64,
    pub map_files: Vec<String>,
    pub glyph_unicode: std::collections::BTreeMap<Vec<u8>, GlyphUnicode>,
}

pub const UNI_UNDEF: i32 = -1;
pub const UNI_STRING: i32 = -2;

/// A `\\pdfglyphtounicode` entry: a code point, `UNI_UNDEF`, or `UNI_STRING`
/// with the hex sequence in `seq`.
#[derive(Clone, Debug)]
pub struct GlyphUnicode {
    pub code: i32,
    pub seq: Vec<u8>,
}

/// PDF date string as TeX Live's `makepdftime` writes it: `D:YYYYmmddHHMMSS` and
/// `Z` or a `+HH'MM'` offset.
fn pdf_time(secs: i64, utc: bool) -> String {
    use chrono::{Local, TimeZone, Utc};
    let utc_time = Utc.timestamp_opt(secs, 0).single().unwrap_or_default();
    if utc {
        return format!("{}Z", utc_time.format("D:%Y%m%d%H%M%S"));
    }
    let local = Local.from_utc_datetime(&utc_time.naive_utc());
    let offset_minutes = local.offset().local_minus_utc() / 60;
    let stamp = local.format("D:%Y%m%d%H%M%S");
    if offset_minutes == 0 {
        format!("{stamp}Z")
    } else {
        let hours = offset_minutes / 60;
        format!("{stamp}{hours:+03}'{:02}'", (offset_minutes - hours * 60).abs())
    }
}

fn hex_upper(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().flat_map(|b| format!("{b:02X}").into_bytes()).collect()
}

impl Tex {
    fn tex_string(&self, s: i32) -> Vec<u8> {
        (self.strstart[s]..self.strstart[s + 1]).map(|k| self.strpool[k]).collect()
    }

    /// Appends to the string pool as TeX Live's C helpers do; on overflow it
    /// sets `pool_ptr` to `pool_size` so `str_toks` reports the error.
    fn pool_append(&mut self, bytes: &[u8]) {
        if self.poolptr as usize + bytes.len() >= POOLSIZE as usize {
            self.poolptr = POOLSIZE;
            return;
        }
        for &b in bytes {
            self.strpool[self.poolptr] = b;
            self.poolptr += 1;
        }
    }

    fn find_input_file(&self, s: i32) -> Option<(Vec<u8>, Option<std::time::SystemTime>)> {
        let name: Vec<u8> = self.tex_string(s).into_iter().filter(|&c| c != b'"').collect();
        if name.is_empty() {
            return None;
        }
        self.rt.vfs.find_input(&String::from_utf8_lossy(&name))
    }

    pub fn pdftex_warn(&mut self, message: &str) {
        self.println();
        for &b in b"pdfTeX warning: ".iter().chain(message.as_bytes()) {
            self.printchar(b as i32);
        }
        self.println();
    }

    fn dump_int(&mut self, v: i32) {
        let f = self.fmtfile;
        self.rt_fbuf_word_mut(f).set_int(v);
        self.rt_put(f);
    }

    fn undump_int(&mut self) -> i32 {
        let f = self.fmtfile;
        let v = self.rt_fbuf_word(f).int();
        self.rt_get(f);
        v
    }

    fn dump_bytes(&mut self, bytes: &[u8]) {
        self.dump_int(bytes.len() as i32);
        for &b in bytes {
            self.dump_int(b as i32);
        }
    }

    fn undump_bytes(&mut self) -> Vec<u8> {
        let len = self.undump_int();
        (0..len).map(|_| self.undump_int() as u8).collect()
    }

    fn creation_date(&mut self) -> String {
        self.ext_initstarttime();
        pdf_time(self.rt.ext.start_time, std::env::var_os("SOURCE_DATE_EPOCH").is_some())
    }

    /// Rewrites the string that ends at `pool_ptr` and starts at `start`,
    /// appending the converted bytes after it.
    fn convert_pool_tail(&mut self, start: i32, convert: impl Fn(&[u8]) -> Vec<u8>) {
        let input: Vec<u8> = (start..self.poolptr).map(|k| self.strpool[k]).collect();
        let output = convert(&input);
        self.pool_append(&output);
    }
}

fn escape_string(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &ch in input {
        if !(b'!'..=b'~').contains(&ch) {
            out.extend_from_slice(format!("\\{ch:03o}").as_bytes());
            continue;
        }
        if matches!(ch, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(ch);
    }
    out
}

fn escape_name(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &ch in input {
        match ch {
            0 => {}
            1..=32 | 127..=255 | 35 | 37 | 40 | 41 | 47 | 60 | 62 | 91 | 93 | 123 | 125 => {
                out.extend_from_slice(format!("#{ch:02X}").as_bytes())
            }
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_hex(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut high: Option<u8> = None;
    for &ch in input {
        let Some(nibble) = (ch as char).to_digit(16) else { continue };
        match high.take() {
            None => high = Some((nibble as u8) << 4),
            Some(h) => out.push(h + nibble as u8),
        }
    }
    out.extend(high);
    out
}

#[allow(unused_variables)]
impl Tex {
    pub fn ext_allocvffnts(&mut self) {
        unimplemented!("allocvffnts")
    }

    pub fn ext_avlfindobj(&mut self, a0: i32, a1: i32, a2: i32) -> i32 {
        unimplemented!("avlfindobj")
    }

    pub fn ext_avlputobj(&mut self, a0: i32, a1: i32) {
        unimplemented!("avlputobj")
    }

    pub fn ext_checkimageb(&mut self, a0: i32) -> bool {
        unimplemented!("checkimageb")
    }

    pub fn ext_checkimagec(&mut self, a0: i32) -> bool {
        unimplemented!("checkimagec")
    }

    pub fn ext_checkimagei(&mut self, a0: i32) -> bool {
        unimplemented!("checkimagei")
    }

    pub fn ext_checkpdfrestore(&mut self, a0: i32, a1: i32) {
        unimplemented!("checkpdfrestore")
    }

    pub fn ext_checkpdfsave(&mut self, a0: i32, a1: i32) {
        unimplemented!("checkpdfsave")
    }

    pub fn ext_colorstackcurrent(&mut self, a0: i32) -> i32 {
        unimplemented!("colorstackcurrent")
    }

    pub fn ext_colorstackpop(&mut self, a0: i32) -> i32 {
        unimplemented!("colorstackpop")
    }

    pub fn ext_colorstackpush(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("colorstackpush")
    }

    pub fn ext_colorstackset(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("colorstackset")
    }

    pub fn ext_colorstackskippagestart(&mut self, a0: i32) -> i32 {
        unimplemented!("colorstackskippagestart")
    }

    pub fn ext_colorstackused(&mut self) -> i32 {
        unimplemented!("colorstackused")
    }

    pub fn ext_deftounicode(&mut self, a0: i32, a1: i32) {
        let glyph = self.tex_string(a0);
        let raw = self.tex_string(a1);
        let trimmed: &[u8] = {
            let start = raw.iter().position(|&c| c != b' ').unwrap_or(raw.len());
            let end = raw.iter().rposition(|&c| c != b' ').map_or(start, |i| i + 1);
            &raw[start..end]
        };
        let has_space = trimmed.contains(&b' ');
        let valid = trimmed.iter().all(|&c| c == b' ' || c.is_ascii_hexdigit());
        if trimmed.is_empty() || !valid || glyph.is_empty() || glyph == b".notdef" {
            let message = format!(
                "ToUnicode: invalid parameter(s): `{}' => `{}'",
                String::from_utf8_lossy(&glyph),
                String::from_utf8_lossy(trimmed)
            );
            self.pdftex_warn(&message);
            return;
        }
        let entry = if has_space {
            GlyphUnicode { code: UNI_STRING, seq: trimmed.iter().copied().filter(|&c| c != b' ').collect() }
        } else {
            let value = u64::from_str_radix(std::str::from_utf8(trimmed).unwrap(), 16).unwrap_or(u64::MAX);
            if value > 0x10FFFF {
                self.pdftex_warn(&format!("ToUnicode: value out of range [0,10FFFF]: {value:X}"));
                GlyphUnicode { code: UNI_UNDEF, seq: Vec::new() }
            } else {
                GlyphUnicode { code: value as i32, seq: Vec::new() }
            }
        };
        self.rt.ext.glyph_unicode.insert(glyph, entry);
    }

    pub fn ext_deleteimage(&mut self, a0: i32) {
        unimplemented!("deleteimage")
    }

    pub fn ext_dopdffont(&mut self, a0: i32, a1: i32) {
        unimplemented!("dopdffont")
    }

    pub fn ext_dumpimagemeta(&mut self) {
        self.dump_int(0);
    }

    pub fn ext_dumptounicode(&mut self) {
        let entries: Vec<(Vec<u8>, GlyphUnicode)> =
            self.rt.ext.glyph_unicode.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        self.dump_int(entries.len() as i32);
        for (name, entry) in entries {
            self.dump_bytes(&name);
            self.dump_int(entry.code);
            if entry.code == UNI_STRING {
                self.dump_bytes(&entry.seq);
            }
        }
    }

    pub fn ext_epdforigx(&mut self, a0: i32) -> i32 {
        unimplemented!("epdforigx")
    }

    pub fn ext_epdforigy(&mut self, a0: i32) -> i32 {
        unimplemented!("epdforigy")
    }

    pub fn ext_escapehex(&mut self, a0: i32) {
        self.convert_pool_tail(a0, hex_upper);
    }

    pub fn ext_escapename(&mut self, a0: i32) {
        self.convert_pool_tail(a0, escape_name);
    }

    pub fn ext_escapestring(&mut self, a0: i32) {
        self.convert_pool_tail(a0, escape_string);
    }

    pub fn ext_extxnoverd(&mut self, a0: i32, a1: i32, a2: i32) -> i32 {
        let mut r = (a0 as f64) * (a1 as f64) / (a2 as f64);
        if r > f64::EPSILON {
            r += 0.5;
        } else {
            r -= 0.5;
        }
        r as i32
    }

    pub fn ext_flushjbig2page0objects(&mut self) {
        unimplemented!("flushjbig2page0objects")
    }

    pub fn ext_garbagewarning(&mut self) {
        unimplemented!("garbagewarning")
    }

    pub fn ext_getcreationdate(&mut self) {
        let date = self.creation_date();
        self.pool_append(date.as_bytes());
    }

    pub fn ext_getefcode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getefcode")
    }

    pub fn ext_getfiledump(&mut self, a0: i32, a1: i32, a2: i32) {
        let (offset, length) = (a1, a2);
        if length == 0 {
            return;
        }
        if self.poolptr + 2 * length + 1 >= POOLSIZE {
            self.poolptr = POOLSIZE;
            return;
        }
        let Some((bytes, _)) = self.find_input_file(a0) else { return };
        let start = (offset.max(0) as usize).min(bytes.len());
        let end = (start + length as usize).min(bytes.len());
        self.pool_append(&hex_upper(&bytes[start..end]));
    }

    pub fn ext_getfilemoddate(&mut self, a0: i32) {
        let Some((_, Some(modified))) = self.find_input_file(a0) else { return };
        let secs = modified.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let utc = std::env::var_os("FORCE_SOURCE_DATE").is_some()
            && std::env::var_os("SOURCE_DATE_EPOCH").is_some();
        self.pool_append(pdf_time(secs, utc).as_bytes());
    }

    pub fn ext_getfilesize(&mut self, a0: i32) {
        if let Some((bytes, _)) = self.find_input_file(a0) {
            self.pool_append(bytes.len().to_string().as_bytes());
        }
    }

    pub fn ext_getimagegroupref(&mut self, a0: i32) -> i32 {
        unimplemented!("getimagegroupref")
    }

    pub fn ext_getknaccode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getknaccode")
    }

    pub fn ext_getknbccode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getknbccode")
    }

    pub fn ext_getknbscode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getknbscode")
    }

    pub fn ext_getllx(&mut self) -> i32 {
        unimplemented!("getllx")
    }

    pub fn ext_getlly(&mut self) -> i32 {
        unimplemented!("getlly")
    }

    pub fn ext_getlpcode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getlpcode")
    }

    pub fn ext_getmatch(&mut self, a0: i32) {
        unimplemented!("getmatch")
    }

    pub fn ext_getmd5sum(&mut self, a0: i32, a1: bool) {
        let digest = if a1 {
            let Some((bytes, _)) = self.find_input_file(a0) else { return };
            Md5::digest(&bytes)
        } else {
            Md5::digest(self.tex_string(a0))
        };
        if self.poolptr + 32 >= POOLSIZE {
            return;
        }
        self.pool_append(&hex_upper(&digest));
    }

    pub fn ext_getpkcharwidth(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getpkcharwidth")
    }

    pub fn ext_getresnameprefix(&mut self) -> i32 {
        unimplemented!("getresnameprefix")
    }

    pub fn ext_getrpcode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getrpcode")
    }

    pub fn ext_getshbscode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getshbscode")
    }

    pub fn ext_getstbscode(&mut self, a0: i32, a1: i32) -> i32 {
        unimplemented!("getstbscode")
    }

    pub fn ext_geturx(&mut self) -> i32 {
        unimplemented!("geturx")
    }

    pub fn ext_getury(&mut self) -> i32 {
        unimplemented!("getury")
    }

    pub fn ext_hasfmentry(&mut self, a0: i32) -> bool {
        unimplemented!("hasfmentry")
    }

    pub fn ext_hasspacechar(&mut self, a0: i32) -> bool {
        unimplemented!("hasspacechar")
    }

    pub fn ext_imagecolordepth(&mut self, a0: i32) -> i32 {
        unimplemented!("imagecolordepth")
    }

    pub fn ext_imageheight(&mut self, a0: i32) -> i32 {
        unimplemented!("imageheight")
    }

    pub fn ext_imagepages(&mut self, a0: i32) -> i32 {
        unimplemented!("imagepages")
    }

    pub fn ext_imagerotate(&mut self, a0: i32) -> i32 {
        unimplemented!("imagerotate")
    }

    pub fn ext_imagewidth(&mut self, a0: i32) -> i32 {
        unimplemented!("imagewidth")
    }

    pub fn ext_imagexres(&mut self, a0: i32) -> i32 {
        unimplemented!("imagexres")
    }

    pub fn ext_imageyres(&mut self, a0: i32) -> i32 {
        unimplemented!("imageyres")
    }

    pub fn ext_initstarttime(&mut self) {
        if self.rt.ext.start_time == 0 {
            self.rt.ext.start_time = std::env::var("SOURCE_DATE_EPOCH")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs() as i64)
                });
        }
    }

    pub fn ext_ispdfimage(&mut self, a0: i32) -> bool {
        unimplemented!("ispdfimage")
    }

    pub fn ext_ispngimage(&mut self, a0: i32) -> bool {
        unimplemented!("ispngimage")
    }

    pub fn ext_isscalable(&mut self, a0: i32) -> bool {
        unimplemented!("isscalable")
    }

    pub fn ext_libpdffinish(&mut self) {
        unimplemented!("libpdffinish")
    }

    pub fn ext_matchstrings(&mut self, a0: i32, a1: i32, a2: i32, a3: bool) {
        unimplemented!("matchstrings")
    }

    pub fn ext_matrixrecalculate(&mut self, a0: i32) {
        unimplemented!("matrixrecalculate")
    }

    pub fn ext_matrixtransformrect(&mut self, a0: i32, a1: i32, a2: i32, a3: i32) {
        unimplemented!("matrixtransformrect")
    }

    pub fn ext_matrixused(&mut self) -> bool {
        unimplemented!("matrixused")
    }

    pub fn ext_newcolorstack(&mut self, a0: i32, a1: i32, a2: bool) -> i32 {
        unimplemented!("newcolorstack")
    }

    pub fn ext_newvfpacket(&mut self, a0: i32) -> i32 {
        unimplemented!("newvfpacket")
    }

    pub fn ext_packetbyte(&mut self) -> i32 {
        unimplemented!("packetbyte")
    }

    pub fn ext_pdfassert(&mut self, a0: bool) {
        unimplemented!("pdfassert")
    }

    pub fn ext_pdfcharmarked(&mut self, a0: i32, a1: i32) -> bool {
        unimplemented!("pdfcharmarked")
    }

    pub fn ext_pdfinitmapfile(&mut self, a0: &[u8]) {
        if self.rt.ext.map_files.is_empty() {
            self.rt.ext.map_files.push(String::from_utf8_lossy(a0).into_owned());
        }
    }

    pub fn ext_pdfmapfile(&mut self, a0: i32) {
        unimplemented!("pdfmapfile")
    }

    pub fn ext_pdfmapline(&mut self, a0: i32) {
        unimplemented!("pdfmapline")
    }

    pub fn ext_pdfmaplinesp(&mut self) {
        unimplemented!("pdfmaplinesp")
    }

    pub fn ext_pdfmarkchar(&mut self, a0: i32, a1: i32) {
        unimplemented!("pdfmarkchar")
    }

    pub fn ext_pdfsetmatrix(&mut self, a0: i32, a1: i32, a2: i32) -> i32 {
        unimplemented!("pdfsetmatrix")
    }

    pub fn ext_pdfshipoutbegin(&mut self, a0: bool) {
        unimplemented!("pdfshipoutbegin")
    }

    pub fn ext_pdfshipoutend(&mut self, a0: bool) {
        unimplemented!("pdfshipoutend")
    }

    pub fn ext_poppacketstate(&mut self) {
        unimplemented!("poppacketstate")
    }

    pub fn ext_printcreationdate(&mut self) {
        unimplemented!("printcreationdate")
    }

    pub fn ext_printid(&mut self, a0: i32) {
        unimplemented!("printid")
    }

    pub fn ext_printidalt(&mut self, a0: i32) {
        unimplemented!("printidalt")
    }

    pub fn ext_printmoddate(&mut self) {
        unimplemented!("printmoddate")
    }

    pub fn ext_pushpacketstate(&mut self) {
        unimplemented!("pushpacketstate")
    }

    pub fn ext_readimage(&mut self, a0: i32, a1: i32, a2: i32, a3: i32, a4: i32, a5: i32, a6: i32, a7: i32) -> i32 {
        unimplemented!("readimage")
    }

    pub fn ext_removepdffile(&mut self) {}

    pub fn ext_restrictedshell(&mut self) -> bool {
        unimplemented!("restrictedshell")
    }

    pub fn ext_setimagegroupref(&mut self, a0: i32, a1: i32) {
        unimplemented!("setimagegroupref")
    }

    pub fn ext_setjobid(&mut self, a0: i32, a1: i32, a2: i32, a3: i32) {
        unimplemented!("setjobid")
    }

    pub fn ext_shellenabledp(&mut self) -> bool {
        unimplemented!("shellenabledp")
    }

    pub fn ext_startpacket(&mut self, a0: i32, a1: i32) {
        unimplemented!("startpacket")
    }

    pub fn ext_storepacket(&mut self, a0: i32, a1: i32, a2: i32) {
        unimplemented!("storepacket")
    }

    pub fn ext_texbopenin(&mut self, a0: i32) -> bool {
        unimplemented!("texbopenin")
    }

    pub fn ext_undumpimagemeta(&mut self, a0: i32, a1: i32, a2: i32) {
        let images = self.undump_int();
        assert_eq!(images, 0, "formats with embedded images are not supported");
    }

    pub fn ext_undumptounicode(&mut self) {
        let count = self.undump_int();
        for _ in 0..count {
            let name = self.undump_bytes();
            let code = self.undump_int();
            let seq = if code == UNI_STRING { self.undump_bytes() } else { Vec::new() };
            self.rt.ext.glyph_unicode.insert(name, GlyphUnicode { code, seq });
        }
    }

    pub fn ext_unescapehex(&mut self, a0: i32) {
        self.convert_pool_tail(a0, unescape_hex);
    }

    pub fn ext_updateimageprocset(&mut self, a0: i32) {
        unimplemented!("updateimageprocset")
    }

    pub fn ext_vfbopenin(&mut self, a0: i32) -> bool {
        unimplemented!("vfbopenin")
    }

    pub fn ext_writefontstuff(&mut self) {
        unimplemented!("writefontstuff")
    }

    pub fn ext_writeimage(&mut self, a0: i32) {
        unimplemented!("writeimage")
    }

    pub fn ext_writepdf(&mut self, a0: i32, a1: i32) {
        unimplemented!("writepdf")
    }

    pub fn ext_writestreamlength(&mut self, a0: i32, a1: i32) {
        unimplemented!("writestreamlength")
    }

    pub fn ext_writezip(&mut self, a0: bool) {
        unimplemented!("writezip")
    }

}
