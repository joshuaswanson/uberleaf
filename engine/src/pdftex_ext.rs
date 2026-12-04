use md5::{Digest, Md5};

use crate::pdftex::{Tex, POOLSIZE};

/// State kept by the routines pdfTeX expects from TeX Live's C library.
#[derive(Clone, Default)]
pub struct ExtState {
    pub start_time: i64,
    pub glyph_unicode: std::sync::Arc<std::collections::BTreeMap<Vec<u8>, GlyphUnicode>>,
    pub page: crate::pdfstate::PageState,
    pub obj_tree: std::collections::HashMap<(i32, i32), i32>,
    pub job_id: Option<String>,
    pub zip: ZipStream,
    pub fonts: crate::fonts::FontState,
    pub vf_packets: Vec<Vec<std::sync::Arc<[u8]>>>,
    pub packet: (usize, usize, usize),
    pub packet_stack: Vec<((usize, usize, usize), i32)>,
    pub last_match: Option<(Vec<u8>, Vec<Option<(usize, usize)>>)>,
    pub snapshots: Option<crate::snapshot::SnapshotSink>,
    pub body_point: BodyPoint,
    /// A fingerprint of each shipped page's compressed stream contents, so a viewer can
    /// tell which pages an edit changed.
    pub page_prints: Vec<u64>,
    print_hash: u64,
    pub sync: crate::synctex::SyncState,
    pub images: crate::images::ImageState,
    pub page_hook: Option<PageHook>,
}

/// Called at each page boundary; returning true abandons the run.
pub type PageHook = std::sync::Arc<dyn Fn(&mut Tex) -> bool + Send + Sync>;

/// Where the document body starts in the main file, and whether the state there was saved.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum BodyPoint {
    #[default]
    Unknown,
    After(usize),
    Saved,
}

/// The end of the line holding the first uncommented `\begin{document}`; once the job has
/// read past it, that line has run and the body has begun.
fn body_start(source: &[u8]) -> Option<usize> {
    let key = b"\\begin{document}";
    let mut line_start = 0;
    for line in source.split(|&b| b == b'\n') {
        let line_end = line_start + line.len();
        let comment = line.iter().position(|&b| b == b'%').unwrap_or(line.len());
        if line[..comment].windows(key.len()).any(|w| w == key) {
            return Some(line_end + 1);
        }
        line_start = line_end + 1;
    }
    None
}

/// The deflate stream of the PDF stream being written, with its level and
/// whether a stream is open. Streams never span a page boundary, where
/// snapshots are taken, so a clone starts without one.
#[derive(Default)]
pub struct ZipStream(pub Option<(flate2::Compress, i32, bool)>);

impl Clone for ZipStream {
    fn clone(&self) -> Self {
        ZipStream(None)
    }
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
    pub(crate) fn name_of_file(&self) -> String {
        let bytes: Vec<u8> = (1..=self.namelength).map(|k| self.nameoffile[k]).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub(crate) fn tex_string(&self, s: i32) -> Vec<u8> {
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

    /// Like tex.web's `undump_int`: advance, then read.
    fn undump_int(&mut self) -> i32 {
        let f = self.fmtfile;
        self.rt_get(f);
        self.rt_fbuf_word(f).int()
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

    fn pdf_room(&mut self, n: i32) {
        if self.pdfosmode && n + self.pdfptr > self.pdfbufsize {
            self.pdfosgetosbuf(n);
        } else if !self.pdfosmode && n + self.pdfptr > self.pdfbufsize {
            self.pdfflush();
        }
    }

    /// Appends bytes to the PDF output buffer as TeX Live's `pdf_puts` does.
    pub(crate) fn pdf_out_bytes(&mut self, bytes: &[u8]) {
        let Some(&last) = bytes.last() else { return };
        if self.pdfosmode || bytes.len() as i32 + 1 <= self.pdfbufsize {
            self.pdf_room(bytes.len() as i32 + 1);
            for &b in bytes {
                self.pdfbuf[self.pdfptr] = b;
                self.pdfptr += 1;
            }
        } else {
            for &b in bytes {
                self.pdf_room(1);
                self.pdfbuf[self.pdfptr] = b;
                self.pdfptr += 1;
            }
        }
        self.pdflastbyte = last as i32;
    }

    fn make_tex_string(&mut self, bytes: &[u8]) -> i32 {
        self.pool_append(bytes);
        self.makestring()
    }

    fn start_time_string(&mut self) -> String {
        self.creation_date()
    }

    fn pdf_id(&mut self, digest: &[u8]) {
        let id = String::from_utf8(hex_upper(digest)).unwrap();
        self.pdf_out_bytes(format!("/ID [<{id}> <{id}>]").as_bytes());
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

    }

    pub fn ext_atsafepoint(&mut self) {
        self.record_page_prints();
        if let Some(sink) = self.rt.ext.snapshots.clone() {
            let mut snapshots = sink.lock().unwrap();
            let snapshot = self.snapshot(snapshots.last());
            snapshots.push(snapshot);
        }
        if let Some(hook) = self.rt.ext.page_hook.clone() {
            if hook(self) {
                std::panic::panic_any(crate::runtime::Cancelled);
            }
        }
    }

    /// The fingerprint of every page shipped so far.
    pub fn page_prints(&mut self) -> Vec<u64> {
        self.record_page_prints();
        self.rt.ext.page_prints.clone()
    }

    /// Gives every page shipped since the last safe point the hash of the streams written
    /// meanwhile; pages written without compression get a print that never repeats.
    fn record_page_prints(&mut self) {
        static UNIQUE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let ext = &mut self.rt.ext;
        let print = match std::mem::take(&mut ext.print_hash) {
            0 => UNIQUE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) | 1 << 63,
            hash => hash,
        };
        let shipped = self.totalpages.max(0) as usize;
        ext.page_prints.truncate(shipped);
        while ext.page_prints.len() < shipped {
            ext.page_prints.push(print);
        }
    }

    pub fn ext_atbodypoint(&mut self) {
        if self.rt.ext.body_point == BodyPoint::Saved {
            return;
        }
        let Some(sink) = self.rt.ext.snapshots.clone() else { return };
        let (source, read) = self.rt.read_progress(self.inputfile[1]);
        let after = match self.rt.ext.body_point {
            BodyPoint::After(at) => at,
            _ => match body_start(source) {
                Some(at) => {
                    self.rt.ext.body_point = BodyPoint::After(at);
                    at
                }
                None => {
                    self.rt.ext.body_point = BodyPoint::Saved;
                    return;
                }
            },
        };
        if read <= after as i64 {
            return;
        }
        self.rt.ext.body_point = BodyPoint::Saved;
        let mut snapshots = sink.lock().unwrap();
        let snapshot = self.snapshot(snapshots.last());
        snapshots.push(snapshot);
    }

    pub fn ext_avlfindobj(&mut self, a0: i32, a1: i32, a2: i32) -> i32 {
        let key = if a2 > 0 { -a1 } else { a1 };
        self.rt.ext.obj_tree.get(&(a0, key)).copied().unwrap_or(0)
    }

    pub fn ext_avlputobj(&mut self, a0: i32, a1: i32) {
        let int0 = self.objtab[a0].int0;
        self.rt.ext.obj_tree.entry((a1, int0)).or_insert(a0);
    }

    pub fn ext_checkimageb(&mut self, a0: i32) -> bool {
        a0 & 1 != 0
    }

    pub fn ext_checkimagec(&mut self, a0: i32) -> bool {
        a0 & 2 != 0
    }

    pub fn ext_checkimagei(&mut self, a0: i32) -> bool {
        a0 & 4 != 0
    }

    pub fn ext_checkpdfrestore(&mut self, a0: i32, a1: i32) {
        if let Some(warning) = self.rt.ext.page.restore(a0, a1) {
            self.pdftex_warn(&warning);
        }
    }

    pub fn ext_checkpdfsave(&mut self, a0: i32, a1: i32) {
        self.rt.ext.page.save(a0, a1);
    }

    pub fn ext_colorstackcurrent(&mut self, a0: i32) -> i32 {
        let result = self.rt.ext.page.color_current(a0);
        self.pool_append(&result.output.unwrap_or_default());
        result.literal_mode
    }

    pub fn ext_colorstackpop(&mut self, a0: i32) -> i32 {
        match self.rt.ext.page.color_pop(a0) {
            Ok(result) => {
                self.pool_append(&result.output.unwrap_or_default());
                result.literal_mode
            }
            Err((literal_mode, kind)) => {
                self.pdftex_warn(&format!("pop empty color {kind} stack {a0}"));
                literal_mode
            }
        }
    }

    pub fn ext_colorstackpush(&mut self, a0: i32, a1: i32) -> i32 {
        let color = self.tex_string(a1);
        self.rt.ext.page.color_push(a0, &color)
    }

    pub fn ext_colorstackset(&mut self, a0: i32, a1: i32) -> i32 {
        let color = self.tex_string(a1);
        self.rt.ext.page.color_set(a0, &color)
    }

    pub fn ext_colorstackskippagestart(&mut self, a0: i32) -> i32 {
        self.rt.ext.page.color_skip_page_start(a0)
    }

    pub fn ext_colorstackused(&mut self) -> i32 {
        self.rt.ext.page.color_stacks_used()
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
        std::sync::Arc::make_mut(&mut self.rt.ext.glyph_unicode).insert(glyph, entry);
    }

    pub fn ext_deleteimage(&mut self, a0: i32) {
        self.delete_image(a0)
    }

    pub fn ext_dopdffont(&mut self, a0: i32, a1: i32) {
        self.do_pdf_font(a0, a1);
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
        self.image_orig_x(a0)
    }

    pub fn ext_epdforigy(&mut self, a0: i32) -> i32 {
        self.image_orig_y(a0)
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

    pub fn ext_flushjbig2page0objects(&mut self) {}

    pub fn ext_garbagewarning(&mut self) {
        self.pdftex_warn("dangling objects discarded, no output file produced.");
        self.ext_removepdffile();
    }

    pub fn ext_getcreationdate(&mut self) {
        let date = self.creation_date();
        self.pool_append(date.as_bytes());
    }

    pub fn ext_getefcode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontefbase[a0];
        if base == 0 { 1000 } else { self.pdfmem[base + a1] }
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
        self.image_group_ref(a0)
    }

    pub fn ext_getknaccode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontknacbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_getknbccode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontknbcbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_getknbscode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontknbsbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_getllx(&mut self) -> i32 {
        self.rt.ext.page.rect.0
    }

    pub fn ext_getlly(&mut self) -> i32 {
        self.rt.ext.page.rect.1
    }

    pub fn ext_getlpcode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontlpbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_getmatch(&mut self, a0: i32) {
        let found = self.rt.ext.last_match.as_ref().and_then(|(subject, groups)| {
            let (start, end) = (*groups.get(a0 as usize)?)?;
            let mut text = format!("{start}->").into_bytes();
            text.extend_from_slice(&subject[start..end]);
            Some(text)
        });
        let text = found.unwrap_or_else(|| b"-1->".to_vec());
        self.pool_append(&text);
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
        const NAME_CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let mut crc = flate2::Crc::new();
        crc.update(self.rt.ext.job_id.as_deref().unwrap_or("").as_bytes());
        let mut value = crc.sum() as u64;
        let mut prefix = Vec::new();
        for _ in 0..6 {
            prefix.push(NAME_CHARS[(value % NAME_CHARS.len() as u64) as usize]);
            value /= NAME_CHARS.len() as u64;
        }
        self.make_tex_string(&prefix)
    }

    pub fn ext_getrpcode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontrpbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_getshbscode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontshbsbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_getstbscode(&mut self, a0: i32, a1: i32) -> i32 {
        let base = self.pdffontstbsbase[a0];
        if base == 0 { 0 } else { self.pdfmem[base + a1] }
    }

    pub fn ext_geturx(&mut self) -> i32 {
        self.rt.ext.page.rect.2
    }

    pub fn ext_getury(&mut self) -> i32 {
        self.rt.ext.page.rect.3
    }

    pub fn ext_hasfmentry(&mut self, a0: i32) -> bool {
        self.has_fm_entry(a0)
    }

    pub fn ext_hasspacechar(&mut self, a0: i32) -> bool {
        self.has_space_char(a0)
    }

    pub fn ext_imagecolordepth(&mut self, a0: i32) -> i32 {
        self.image_color_depth(a0)
    }

    pub fn ext_imageheight(&mut self, a0: i32) -> i32 {
        self.image_height(a0)
    }

    pub fn ext_imagepages(&mut self, a0: i32) -> i32 {
        self.image_pages(a0)
    }

    pub fn ext_imagerotate(&mut self, a0: i32) -> i32 {
        self.image_rotate(a0)
    }

    pub fn ext_imagewidth(&mut self, a0: i32) -> i32 {
        self.image_width(a0)
    }

    pub fn ext_imagexres(&mut self, a0: i32) -> i32 {
        self.image_x_res(a0)
    }

    pub fn ext_imageyres(&mut self, a0: i32) -> i32 {
        self.image_y_res(a0)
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

    pub fn ext_setdateandtime(&mut self) {
        use chrono::{Datelike, TimeZone, Timelike};
        self.ext_initstarttime();
        let forced = std::env::var_os("FORCE_SOURCE_DATE").is_some_and(|v| v == "1");
        let fields = |t: chrono::NaiveDateTime| (t.hour() * 60 + t.minute(), t.day(), t.month(), t.year());
        let utc = chrono::Utc.timestamp_opt(self.rt.ext.start_time, 0).unwrap();
        let (time, day, month, year) = if forced {
            fields(utc.naive_utc())
        } else {
            fields(utc.with_timezone(&chrono::Local).naive_local())
        };
        self.systime = time as i32;
        self.sysday = day as i32;
        self.sysmonth = month as i32;
        self.sysyear = year;
    }

    pub fn ext_ispdfimage(&mut self, a0: i32) -> bool {
        self.is_pdf_image(a0)
    }

    pub fn ext_ispngimage(&mut self, a0: i32) -> bool {
        self.is_png_image(a0)
    }

    pub fn ext_isscalable(&mut self, a0: i32) -> bool {
        self.is_scalable(a0)
    }

    pub fn ext_libpdffinish(&mut self) {

    }

    pub fn ext_matchstrings(&mut self, a0: i32, a1: i32, a2: i32, a3: bool) {
        if self.poolptr + 10 >= POOLSIZE {
            self.poolptr = POOLSIZE;
            return;
        }
        let pattern = String::from_utf8_lossy(&self.tex_string(a0)).into_owned();
        let regex = regex::bytes::RegexBuilder::new(&pattern).case_insensitive(a3).build();
        let regex = match regex {
            Ok(regex) => regex,
            Err(e) => {
                self.pdftex_warn(&format!("\\pdfmatch: {e}"));
                self.pool_append(b"-1");
                return;
            }
        };
        let subject = self.tex_string(a1);
        let count = if a2 < 0 { 10 } else { a2 as usize };
        let groups = regex.captures(&subject).map(|caps| {
            (0..count).map(|i| caps.get(i).map(|m| (m.start(), m.end()))).collect::<Vec<_>>()
        });
        let matched = groups.is_some();
        self.rt.ext.last_match = groups.map(|g| (subject, g));
        self.pool_append(if matched { b"1" } else { b"0" });
    }

    pub fn ext_matrixrecalculate(&mut self, a0: i32) {
        self.rt.ext.page.recalculate(a0);
    }

    pub fn ext_matrixtransformrect(&mut self, a0: i32, a1: i32, a2: i32, a3: i32) {
        self.rt.ext.page.transform_rect(a0, a1, a2, a3);
    }

    pub fn ext_matrixused(&mut self) -> bool {
        self.rt.ext.page.matrix_used()
    }

    pub fn ext_newcolorstack(&mut self, a0: i32, a1: i32, a2: bool) -> i32 {
        let init = self.tex_string(a0);
        self.rt.ext.page.new_color_stack(&init, a1, a2)
    }

    pub fn ext_newvfpacket(&mut self, a0: i32) -> i32 {
        let n = (self.fontec[a0] as i32 - self.fontbc[a0] as i32 + 1).max(0) as usize;
        self.rt.ext.vf_packets.push(vec![std::sync::Arc::from(&[][..]); n]);
        self.rt.ext.vf_packets.len() as i32 - 1
    }

    pub fn ext_packetbyte(&mut self) -> i32 {
        let (base, index, pos) = self.rt.ext.packet;
        self.rt.ext.packet.2 += 1;
        self.vfpacketlength -= 1;
        self.rt.ext.vf_packets[base][index][pos] as i32
    }

    pub fn ext_pdfassert(&mut self, a0: bool) {
        assert!(a0, "pdfTeX internal assertion failed");
    }

    pub fn ext_pdfcharmarked(&mut self, a0: i32, a1: i32) -> bool {
        self.pdfcharused[a0][a1 / 8] & (1 << (a1 % 8)) != 0
    }

    pub fn ext_pdfinitmapfile(&mut self, a0: &[u8]) {
        self.rt.ext.fonts.maps.init(&String::from_utf8_lossy(a0));
    }

    pub fn ext_pdfmapfile(&mut self, a0: i32) {
        let s = self.tokenstostring(a0);
        let item = self.tex_string(s);
        self.process_map_item(&item, true);
        self.flushstr(self.lasttokensstring);
    }

    pub fn ext_pdfmapline(&mut self, a0: i32) {
        let s = self.tokenstostring(a0);
        let item = self.tex_string(s);
        self.process_map_item(&item, false);
        self.flushstr(self.lasttokensstring);
    }

    pub fn ext_pdfmaplinesp(&mut self) {
        self.process_map_item(b"=pdftexspace PdfTeX-Space <pdftexspace.pfb", false);
    }

    pub fn ext_pdfmarkchar(&mut self, a0: i32, a1: i32) {
        self.pdfcharused[a0][a1 / 8] |= 1 << (a1 % 8);
    }

    pub fn ext_pdfsetmatrix(&mut self, a0: i32, a1: i32, a2: i32) -> i32 {
        let spec: Vec<u8> = (a0..self.poolptr).map(|k| self.strpool[k]).collect();
        self.rt.ext.page.set_matrix(&spec, a1, a2) as i32
    }

    pub fn ext_pdfshipoutbegin(&mut self, a0: bool) {
        self.rt.ext.page.shipout_begin(a0);
    }

    pub fn ext_pdfshipoutend(&mut self, a0: bool) {
        let unmatched = self.rt.ext.page.unmatched_saves();
        if unmatched > 0 {
            panic!("pdfTeX error: {unmatched} unmatched \\pdfsave after {} shipout", if a0 { "page" } else { "form" });
        }
    }

    pub fn ext_poppacketstate(&mut self) {
        let (packet, length) = self.rt.ext.packet_stack.pop().expect("pdfTeX error: packet stack empty, impossible to pop");
        self.rt.ext.packet = packet;
        self.vfpacketlength = length;
    }

    pub fn ext_printcreationdate(&mut self) {
        let date = self.start_time_string();
        self.pdf_out_bytes(format!("/CreationDate ({date})\n").as_bytes());
    }

    pub fn ext_printid(&mut self, a0: i32) {
        let mut hasher = Md5::new();
        hasher.update(self.start_time_string().as_bytes());
        hasher.update(self.tex_string(a0));
        let digest = hasher.finalize();
        self.pdf_id(&digest);
    }

    pub fn ext_printidalt(&mut self, a0: i32) {
        let s = self.tokenstostring(a0);
        let text = self.tex_string(s);
        self.flushstr(self.lasttokensstring);
        if text.is_empty() {
            return;
        }
        let digest = Md5::digest(&text);
        self.pdf_id(&digest);
    }

    pub fn ext_printmoddate(&mut self) {
        let date = self.start_time_string();
        self.pdf_out_bytes(format!("/ModDate ({date})\n").as_bytes());
    }

    pub fn ext_pushpacketstate(&mut self) {
        let state = (self.rt.ext.packet, self.vfpacketlength);
        self.rt.ext.packet_stack.push(state);
    }

    pub fn ext_readimage(&mut self, a0: i32, a1: i32, a2: i32, a3: i32, a4: i32, a5: i32, a6: i32, a7: i32) -> i32 {
        self.read_image(a0, a1, a3, a4, a5, a6, a7)
    }

    pub fn ext_removepdffile(&mut self) {}

    pub fn ext_restrictedshell(&mut self) -> bool {
        false
    }

    pub fn ext_setimagegroupref(&mut self, a0: i32, a1: i32) {
        self.set_image_group_ref(a0, a1)
    }

    pub fn ext_setjobid(&mut self, a0: i32, a1: i32, a2: i32, a3: i32) {
        if self.rt.ext.job_id.is_some() {
            return;
        }
        let name = String::from_utf8_lossy(&self.tex_string(self.jobname)).into_owned();
        let format = String::from_utf8_lossy(&self.tex_string(self.formatident)).into_owned();
        self.rt.ext.job_id = Some(format!(
            "{a0:04}/{a1:02}/{a2:02} {:02}:{:02} {name} {format} This is pdfTeX, Version 3.141592653-2.6-1.40.29 (uberleaf)",
            a3 / 60,
            a3 % 60
        ));
    }

    pub fn ext_shellenabledp(&mut self) -> bool {
        false
    }

    pub fn ext_startpacket(&mut self, a0: i32, a1: i32) {
        let base = self.vfpacketbase[a0] as usize;
        let index = (a1 - self.fontbc[a0] as i32) as usize;
        self.rt.ext.packet = (base, index, 0);
        self.vfpacketlength = self.rt.ext.vf_packets[base][index].len() as i32;
    }

    pub fn ext_storepacket(&mut self, a0: i32, a1: i32, a2: i32) {
        let data = self.tex_string(a2);
        let base = self.vfpacketbase[a0] as usize;
        let index = (a1 - self.fontbc[a0] as i32) as usize;
        self.rt.ext.vf_packets[base][index] = data.into();
    }

    pub fn ext_texbopenin(&mut self, a0: i32) -> bool {
        let name = self.name_of_file();
        let data = self.rt.vfs.read_kind(&name, crate::texlive::SearchKind::Tex);
        let found = data.is_some();
        self.rt_reset_found(a0, name, data);
        found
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
            std::sync::Arc::make_mut(&mut self.rt.ext.glyph_unicode).insert(name, GlyphUnicode { code, seq });
        }
    }

    pub fn ext_unescapehex(&mut self, a0: i32) {
        self.convert_pool_tail(a0, unescape_hex);
    }

    pub fn ext_updateimageprocset(&mut self, a0: i32) {
        self.update_image_procset(a0)
    }

    pub fn ext_vfbopenin(&mut self, a0: i32) -> bool {
        let name = self.name_of_file();
        let data = self.rt.vfs.read_kind(&name, crate::texlive::SearchKind::Vf);
        let found = data.is_some();
        self.rt_reset_found(a0, name, data);
        found
    }

    pub fn ext_writefontstuff(&mut self) {
        self.write_font_stuff();
    }

    pub fn ext_writeimage(&mut self, a0: i32) {
        self.write_image(a0)
    }

    pub fn ext_writepdf(&mut self, a0: i32, a1: i32) {
        let bytes: Vec<u8> = (a0..=a1).map(|k| self.pdfbuf[k]).collect();
        self.rt.output_bytes(self.pdffile).extend_from_slice(&bytes);
    }

    pub fn ext_writestreamlength(&mut self, a0: i32, a1: i32) {
        if self.fixedpdfdraftmode != 0 {
            return;
        }
        let digits = a0.to_string();
        self.rt.output_bytes(self.pdffile).overwrite(a1 as usize, digits.as_bytes());
    }

    pub fn ext_writezip(&mut self, a0: bool) {
        use flate2::{Compress, Compression, FlushCompress, Status};
        let level = self.getpdfcompresslevel();
        match &mut self.rt.ext.zip.0 {
            Some((_, _, true)) => {}
            Some((stream, old_level, open)) if *old_level == level => {
                stream.reset();
                *open = true;
            }
            zip => *zip = Some((Compress::new(Compression::new(level as u32), true), level, true)),
        }
        let input: Vec<u8> = (0..self.pdfptr).map(|k| self.pdfbuf[k]).collect();
        let mut hash = self.rt.ext.print_hash ^ 0xcbf2_9ce4_8422_2325;
        for &byte in &input {
            hash = (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3);
        }
        self.rt.ext.print_hash = hash | 1;
        let (stream, _, open) = self.rt.ext.zip.0.as_mut().unwrap();
        let flush = if a0 { FlushCompress::Finish } else { FlushCompress::None };
        let mut output = Vec::with_capacity(input.len() / 2 + 64);
        let mut consumed = 0;
        loop {
            if output.capacity() - output.len() < 4096 {
                output.reserve(65536);
            }
            let before = stream.total_in();
            let status = stream.compress_vec(&input[consumed..], &mut output, flush).expect("deflate failed");
            consumed += (stream.total_in() - before) as usize;
            if a0 && status == Status::StreamEnd {
                *open = false;
                break;
            }
            if !a0 && consumed == input.len() && output.capacity() > output.len() {
                break;
            }
        }
        let total_out = stream.total_out() as i32;
        if let Some(&last) = output.last() {
            self.pdflastbyte = last as i32;
        }
        self.pdfgone += output.len() as i32;
        self.rt.output_bytes(self.pdffile).extend_from_slice(&output);
        self.pdfstreamlength = total_out;
    }

}
