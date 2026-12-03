//! Images placed with `\pdfximage`: TeX Live's writeimg.c, writepng.c, writejpg.c
//! and pdftoepdf.cc.

use std::collections::HashMap;
use std::sync::Arc;

use crate::pdftex::Tex;

const IMAGE_B: i32 = 1;
const IMAGE_C: i32 = 2;
const IMAGE_I: i32 = 4;

const BOX_MEDIA: i32 = 1;
const BOX_CROP: i32 = 2;
const BOX_BLEED: i32 = 3;
const BOX_TRIM: i32 = 4;
const BOX_ART: i32 = 5;

/// One big point in scaled points, as pdfTeX's `bp2int` computes it.
const SP_PER_BP: f64 = 7227.0 * 65536.0 / 7200.0;

#[derive(Clone)]
pub struct Image {
    name: String,
    data: Arc<Vec<u8>>,
    kind: Kind,
    width: i32,
    height: i32,
    x_res: i32,
    y_res: i32,
    color_depth: i32,
    rotate: i32,
    pages: i32,
    orig_x: i32,
    orig_y: i32,
    group_ref: i32,
    procset: i32,
    colorspace: i32,
    pdf_minor: i32,
    smask: i32,
}

#[derive(Clone)]
enum Kind {
    Png,
    Jpeg { components: u8, adobe: bool },
    Pdf { page: i32, bbox: [f64; 4] },
}

#[derive(Clone, Default)]
pub struct ImageState {
    images: Vec<Image>,
}

fn sp(bp: f64) -> i32 {
    (bp * SP_PER_BP).round() as i32
}

fn real(x: f64) -> String {
    let text = format!("{:.6}", x);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

struct PngChunks<'a> {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    interlace: u8,
    palette: Option<&'a [u8]>,
    transparency: bool,
    resolution: Option<(u32, u32)>,
    idat: Vec<&'a [u8]>,
}

fn png_chunks(data: &[u8]) -> Result<PngChunks<'_>, String> {
    let mut chunks = PngChunks {
        width: 0,
        height: 0,
        bit_depth: 0,
        color_type: 0,
        interlace: 0,
        palette: None,
        transparency: false,
        resolution: None,
        idat: Vec::new(),
    };
    let mut at = 8;
    while at + 8 <= data.len() {
        let length = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let kind = &data[at + 4..at + 8];
        let body = data.get(at + 8..at + 8 + length).ok_or("truncated PNG chunk")?;
        match kind {
            b"IHDR" => {
                chunks.width = u32::from_be_bytes(body[0..4].try_into().unwrap());
                chunks.height = u32::from_be_bytes(body[4..8].try_into().unwrap());
                chunks.bit_depth = body[8];
                chunks.color_type = body[9];
                chunks.interlace = body[12];
            }
            b"PLTE" => chunks.palette = Some(body),
            b"tRNS" => chunks.transparency = true,
            b"pHYs" if body.len() >= 9 && body[8] == 1 => {
                let x = u32::from_be_bytes(body[0..4].try_into().unwrap());
                let y = u32::from_be_bytes(body[4..8].try_into().unwrap());
                chunks.resolution = Some((x, y));
            }
            b"IDAT" => chunks.idat.push(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + length;
    }
    if chunks.width == 0 {
        return Err("PNG file has no header".into());
    }
    Ok(chunks)
}

struct JpegInfo {
    width: i32,
    height: i32,
    precision: i32,
    components: u8,
    adobe: bool,
    resolution: (i32, i32),
}

fn jpeg_info(data: &[u8]) -> Result<JpegInfo, String> {
    let mut at = 2;
    let mut resolution = (0, 0);
    let mut adobe = false;
    while at + 4 <= data.len() {
        if data[at] != 0xFF {
            at += 1;
            continue;
        }
        let marker = data[at + 1];
        if marker == 0xFF || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at += if marker == 0xFF { 1 } else { 2 };
            continue;
        }
        let length = u16::from_be_bytes([data[at + 2], data[at + 3]]) as usize;
        let body = data.get(at + 4..at + 2 + length).ok_or("truncated JPEG segment")?;
        match marker {
            0xE0 if body.starts_with(b"JFIF\0") && body.len() >= 12 => {
                let x = u16::from_be_bytes([body[8], body[9]]) as i32;
                let y = u16::from_be_bytes([body[10], body[11]]) as i32;
                resolution = match body[7] {
                    1 => (x, y),
                    2 => ((x as f64 * 2.54).round() as i32, (y as f64 * 2.54).round() as i32),
                    _ => (0, 0),
                };
            }
            0xEE if body.starts_with(b"Adobe") => adobe = true,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return Ok(JpegInfo {
                    precision: body[0] as i32,
                    height: u16::from_be_bytes([body[1], body[2]]) as i32,
                    width: u16::from_be_bytes([body[3], body[4]]) as i32,
                    components: body[5],
                    adobe,
                    resolution,
                });
            }
            0xDA => break,
            _ => {}
        }
        at += 2 + length;
    }
    Err("JPEG file has no frame header".into())
}

fn inherited<'a>(doc: &'a lopdf::Document, page: lopdf::ObjectId, key: &[u8]) -> Option<&'a lopdf::Object> {
    let mut dict = doc.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Ok(value) = dict.get(key) {
            return Some(value);
        }
        let parent = dict.get(b"Parent").ok()?.as_reference().ok()?;
        dict = doc.get_dictionary(parent).ok()?;
    }
    None
}

fn number(doc: &lopdf::Document, object: &lopdf::Object) -> Option<f64> {
    match doc.dereference(object).ok()?.1 {
        lopdf::Object::Integer(i) => Some(*i as f64),
        lopdf::Object::Real(r) => Some(*r as f64),
        _ => None,
    }
}

fn rectangle(doc: &lopdf::Document, page: lopdf::ObjectId, key: &[u8]) -> Option<[f64; 4]> {
    let object = inherited(doc, page, key)?;
    let array = doc.dereference(object).ok()?.1.as_array().ok()?;
    if array.len() != 4 {
        return None;
    }
    let v: Vec<f64> = array.iter().filter_map(|o| number(doc, o)).collect();
    (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn page_box(doc: &lopdf::Document, page: lopdf::ObjectId, which: i32) -> [f64; 4] {
    let media = rectangle(doc, page, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let clip = |b: [f64; 4]| [b[0].max(media[0]), b[1].max(media[1]), b[2].min(media[2]), b[3].min(media[3])];
    let crop = rectangle(doc, page, b"CropBox").map(clip).unwrap_or(media);
    let key: &[u8] = match which {
        BOX_MEDIA => return media,
        BOX_CROP => return crop,
        BOX_BLEED => b"BleedBox",
        BOX_TRIM => b"TrimBox",
        BOX_ART => b"ArtBox",
        _ => return crop,
    };
    rectangle(doc, page, key).map(clip).unwrap_or(crop)
}

fn pdf_version(version: &str) -> (i32, i32) {
    let mut parts = version.trim().split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor)
}

/// Serialises objects of an included PDF, renumbering the indirect ones it reaches.
struct Copier<'a> {
    doc: &'a lopdf::Document,
    numbers: HashMap<lopdf::ObjectId, i32>,
    pending: Vec<(lopdf::ObjectId, i32)>,
}

impl Copier<'_> {
    fn name(out: &mut Vec<u8>, name: &[u8]) {
        out.push(b'/');
        for &b in name {
            if b.is_ascii_graphic() && !b"#()<>[]{}/%".contains(&b) {
                out.push(b);
            } else {
                out.extend_from_slice(format!("#{b:02X}").as_bytes());
            }
        }
    }

    fn write(&mut self, tex: &mut Tex, out: &mut Vec<u8>, object: &lopdf::Object) {
        use lopdf::Object::*;
        match object {
            Null => out.extend_from_slice(b"null"),
            Boolean(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
            Integer(i) => out.extend_from_slice(i.to_string().as_bytes()),
            Real(r) => out.extend_from_slice(real(*r as f64).as_bytes()),
            Name(n) => Self::name(out, n),
            String(s, _) => {
                out.push(b'<');
                for b in s {
                    out.extend_from_slice(format!("{b:02X}").as_bytes());
                }
                out.push(b'>');
            }
            Array(items) => {
                out.push(b'[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(b' ');
                    }
                    self.write(tex, out, item);
                }
                out.push(b']');
            }
            Dictionary(dict) => self.dictionary(tex, out, dict, &[]),
            Stream(stream) => self.dictionary(tex, out, &stream.dict, &[]),
            Reference(id) => {
                let number = self.number(tex, *id);
                out.extend_from_slice(format!("{number} 0 R").as_bytes());
            }
        }
    }

    fn dictionary(&mut self, tex: &mut Tex, out: &mut Vec<u8>, dict: &lopdf::Dictionary, skip: &[&[u8]]) {
        let is_page = dict.get(b"Type").ok().and_then(|t| t.as_name().ok()) == Some(b"Page".as_slice());
        out.extend_from_slice(b"<<");
        for (key, value) in dict.iter() {
            if skip.contains(&key.as_slice()) {
                continue;
            }
            Self::name(out, key);
            out.push(b' ');
            if is_page && key == b"Parent" {
                out.extend_from_slice(b"null");
            } else {
                self.write(tex, out, value);
            }
            out.push(b'\n');
        }
        out.extend_from_slice(b">>");
    }

    fn number(&mut self, tex: &mut Tex, id: lopdf::ObjectId) -> i32 {
        if let Some(&n) = self.numbers.get(&id) {
            return n;
        }
        let n = tex.pdfnewobjnum();
        self.numbers.insert(id, n);
        self.pending.push((id, n));
        n
    }

    fn flush(&mut self, tex: &mut Tex) {
        while let Some((id, number)) = self.pending.pop() {
            let object = match self.doc.get_object(id) {
                Ok(object) => object.clone(),
                Err(_) => lopdf::Object::Null,
            };
            let mut out = Vec::new();
            if let lopdf::Object::Stream(stream) = &object {
                tex.pdfbeginobj(number, 0);
                self.dictionary(tex, &mut out, &stream.dict, &[b"Length"]);
                out.truncate(out.len() - 2);
                out.extend_from_slice(format!("/Length {}\n>>\nstream\n", stream.content.len()).as_bytes());
                tex.pdf_out_large(&out);
                tex.pdf_out_large(&stream.content);
                tex.pdf_out_large(b"\nendstream\n");
            } else {
                tex.pdfbeginobj(number, 2);
                self.write(tex, &mut out, &object);
                out.push(b'\n');
                tex.pdf_out_large(&out);
            }
            tex.pdfendobj();
        }
    }
}

impl Tex {
    pub(crate) fn pdf_out_large(&mut self, bytes: &[u8]) {
        let chunk = ((self.pdfbufsize - 1).max(1)) as usize;
        for piece in bytes.chunks(chunk) {
            self.pdf_out_bytes(piece);
        }
    }

    fn image(&self, i: i32) -> &Image {
        &self.rt.ext.images.images[(i - 1) as usize]
    }

    fn image_mut(&mut self, i: i32) -> &mut Image {
        &mut self.rt.ext.images.images[(i - 1) as usize]
    }

    fn image_fail(&mut self, message: &str) -> ! {
        panic!("pdfTeX error (image): {message}");
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn read_image(&mut self, s: i32, page: i32, colorspace: i32, pagebox: i32, major: i32, minor: i32, errorlevel: i32) -> i32 {
        let raw: Vec<u8> = self.tex_string(s).into_iter().filter(|&c| c != b'"').collect();
        let name = String::from_utf8_lossy(&raw).into_owned();
        let Some((bytes, _)) = self.rt.vfs.find_input(&name) else {
            self.image_fail(&format!("cannot find image file '{name}'"));
        };
        let data = Arc::new(bytes);
        let mut image = Image {
            name: name.clone(),
            data: data.clone(),
            kind: Kind::Png,
            width: 0,
            height: 0,
            x_res: 0,
            y_res: 0,
            color_depth: 0,
            rotate: 0,
            pages: 1,
            orig_x: 0,
            orig_y: 0,
            group_ref: 0,
            procset: 0,
            colorspace,
            pdf_minor: minor,
            smask: 0,
        };
        if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            let png = png_chunks(&data).unwrap_or_else(|e| self.image_fail(&format!("{name}: {e}")));
            image.width = png.width as i32;
            image.height = png.height as i32;
            image.color_depth = png.bit_depth as i32;
            if let Some((x, y)) = png.resolution {
                image.x_res = (x as f64 * 0.0254).round() as i32;
                image.y_res = (y as f64 * 0.0254).round() as i32;
            }
            if png.color_type & 4 != 0 {
                image.smask = self.pdfnewobjnum();
            }
            image.procset = match png.color_type {
                3 => IMAGE_I,
                0 | 4 => IMAGE_B,
                _ => IMAGE_C,
            };
        } else if data.starts_with(b"\xFF\xD8") {
            let jpeg = jpeg_info(&data).unwrap_or_else(|e| self.image_fail(&format!("{name}: {e}")));
            image.width = jpeg.width;
            image.height = jpeg.height;
            image.color_depth = jpeg.precision;
            image.x_res = jpeg.resolution.0;
            image.y_res = jpeg.resolution.1;
            image.procset = if jpeg.components == 1 { IMAGE_B } else { IMAGE_C };
            image.kind = Kind::Jpeg { components: jpeg.components, adobe: jpeg.adobe };
        } else if data.windows(5).take(1024).any(|w| w == b"%PDF-") {
            let doc = lopdf::Document::load_mem(&data).unwrap_or_else(|e| self.image_fail(&format!("{name}: {e}")));
            let (found_major, found_minor) = pdf_version(&doc.version);
            if (found_major, found_minor) > (major, minor) {
                let message = format!(
                    "PDF inclusion: found PDF version <{found_major}.{found_minor}>, but at most version <{major}.{minor}> allowed"
                );
                if errorlevel > 0 {
                    self.image_fail(&message);
                } else if errorlevel == 0 {
                    self.pdftex_warn(&message);
                }
            }
            let pages = doc.get_pages();
            image.pages = pages.len() as i32;
            let Some(&page_id) = pages.get(&(page.max(1) as u32)) else {
                self.image_fail(&format!("PDF inclusion: required page <{page}> does not exist"));
            };
            let bbox = page_box(&doc, page_id, pagebox);
            image.width = sp(bbox[2] - bbox[0]);
            image.height = sp(bbox[3] - bbox[1]);
            image.orig_x = sp(bbox[0]);
            image.orig_y = sp(bbox[1]);
            image.rotate = inherited(&doc, page_id, b"Rotate")
                .and_then(|r| number(&doc, r))
                .map_or(0, |r| (r as i32).rem_euclid(360) / 90 * 90);
            image.group_ref = if doc.get_dictionary(page_id).is_ok_and(|d| d.has(b"Group")) { -1 } else { 0 };
            image.kind = Kind::Pdf { page: page.max(1), bbox };
        } else {
            self.image_fail(&format!("unknown graphics file format for '{name}'"));
        }
        self.rt.ext.images.images.push(image);
        self.rt.ext.images.images.len() as i32
    }

    pub(crate) fn image_width(&self, i: i32) -> i32 {
        self.image(i).width
    }

    pub(crate) fn image_height(&self, i: i32) -> i32 {
        self.image(i).height
    }

    pub(crate) fn image_x_res(&self, i: i32) -> i32 {
        self.image(i).x_res
    }

    pub(crate) fn image_y_res(&self, i: i32) -> i32 {
        self.image(i).y_res
    }

    pub(crate) fn image_rotate(&self, i: i32) -> i32 {
        self.image(i).rotate
    }

    pub(crate) fn image_pages(&self, i: i32) -> i32 {
        self.image(i).pages
    }

    pub(crate) fn image_color_depth(&self, i: i32) -> i32 {
        self.image(i).color_depth
    }

    pub(crate) fn image_orig_x(&self, i: i32) -> i32 {
        self.image(i).orig_x
    }

    pub(crate) fn image_orig_y(&self, i: i32) -> i32 {
        self.image(i).orig_y
    }

    pub(crate) fn is_pdf_image(&self, i: i32) -> bool {
        matches!(self.image(i).kind, Kind::Pdf { .. })
    }

    pub(crate) fn is_png_image(&self, i: i32) -> bool {
        matches!(self.image(i).kind, Kind::Png)
    }

    pub(crate) fn image_group_ref(&self, i: i32) -> i32 {
        self.image(i).group_ref
    }

    pub(crate) fn set_image_group_ref(&mut self, i: i32, n: i32) {
        self.image_mut(i).group_ref = n;
    }

    pub(crate) fn update_image_procset(&mut self, i: i32) {
        self.pdfimageprocset |= self.image(i).procset;
    }

    pub(crate) fn delete_image(&mut self, i: i32) {
        self.image_mut(i).data = Arc::default();
    }

    pub(crate) fn write_image(&mut self, i: i32) {
        let image = self.image(i).clone();
        let shown = if image.name.starts_with('/') || image.name.starts_with("./") {
            format!(" <{}", image.name)
        } else {
            format!(" <./{}", image.name)
        };
        for b in shown.bytes() {
            self.printchar(b as i32);
        }
        match image.kind {
            Kind::Png => self.write_png(&image),
            Kind::Jpeg { components, adobe } => self.write_jpeg(&image, components, adobe),
            Kind::Pdf { page, bbox } => self.write_pdf_page(&image, page, bbox),
        }
        self.printchar(b'>' as i32);
    }

    fn colorspace_entry(&self, image: &Image, default: &str) -> String {
        if image.colorspace != 0 {
            format!("/ColorSpace {} 0 R\n", image.colorspace)
        } else {
            format!("/ColorSpace {default}\n")
        }
    }

    fn raw_stream(&mut self, dict: &str, data: &[u8]) {
        self.pdf_out_large(format!("{dict}/Length {}\n>>\nstream\n", data.len()).as_bytes());
        self.pdf_out_large(data);
        self.pdf_out_large(b"\nendstream\n");
        self.pdfendobj();
    }

    fn write_jpeg(&mut self, image: &Image, components: u8, adobe: bool) {
        let space = match components {
            1 => "/DeviceGray".to_string(),
            4 => "/DeviceCMYK".to_string(),
            _ => "/DeviceRGB".to_string(),
        };
        let mut dict = format!(
            "/Type /XObject\n/Subtype /Image\n/Width {}\n/Height {}\n/BitsPerComponent {}\n",
            image.width, image.height, image.color_depth
        );
        dict.push_str(&self.colorspace_entry(image, &space));
        if components == 4 && adobe {
            dict.push_str("/Decode [1 0 1 0 1 0 1 0]\n");
        }
        dict.push_str("/Filter /DCTDecode\n");
        let data = image.data.clone();
        self.raw_stream(&dict, &data);
    }

    fn write_png(&mut self, image: &Image) {
        let data = image.data.clone();
        let png = png_chunks(&data).unwrap_or_else(|e| self.image_fail(&e));
        let mut dict = format!("/Type /XObject\n/Subtype /Image\n/Width {}\n/Height {}\n", png.width, png.height);
        let copyable = png.interlace == 0
            && !png.transparency
            && matches!(png.color_type, 0 | 2 | 3)
            && (png.bit_depth <= 8 || image.pdf_minor >= 5);
        if copyable {
            for b in " (PNG copy)".bytes() {
                self.printchar(b as i32);
            }
            let colors = if png.color_type == 2 { 3 } else { 1 };
            let mut palette = None;
            let space = match png.color_type {
                3 => {
                    let entries = png.palette.map_or(0, |p| p.len() / 3);
                    let n = self.pdfnewobjnum();
                    palette = Some(n);
                    format!("[/Indexed /DeviceRGB {} {n} 0 R]", entries.saturating_sub(1))
                }
                0 => "/DeviceGray".into(),
                _ => "/DeviceRGB".into(),
            };
            dict.push_str(&format!("/BitsPerComponent {}\n", png.bit_depth));
            dict.push_str(&self.colorspace_entry(image, &space));
            dict.push_str(&format!(
                "/Filter /FlateDecode\n/DecodeParms << /Colors {colors} /Columns {} /BitsPerComponent {} /Predictor 10 >>\n",
                png.width, png.bit_depth
            ));
            let idat: Vec<u8> = png.idat.concat();
            self.raw_stream(&dict, &idat);
            if let (Some(n), Some(bytes)) = (palette, png.palette) {
                self.pdfbegindict(n, 0);
                self.pdfbeginstream();
                self.pdf_out_large(bytes);
                self.pdfendstream();
            }
            return;
        }

        let mut decoder = png::Decoder::new(std::io::Cursor::new(&data[..]));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().unwrap_or_else(|e| self.image_fail(&format!("{}: {e}", image.name)));
        let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let frame = reader.next_frame(&mut pixels).unwrap_or_else(|e| self.image_fail(&format!("{}: {e}", image.name)));
        pixels.truncate(frame.buffer_size());
        let (channels, gray) = match frame.color_type {
            png::ColorType::Grayscale => (1, true),
            png::ColorType::GrayscaleAlpha => (2, true),
            png::ColorType::Rgb => (3, false),
            _ => (4, false),
        };
        let has_alpha = channels == 2 || channels == 4;
        let colors = if has_alpha { channels - 1 } else { channels };
        let (color, alpha): (Vec<u8>, Vec<u8>) = if has_alpha {
            let mut color = Vec::with_capacity(pixels.len());
            let mut alpha = Vec::with_capacity(pixels.len() / channels);
            for px in pixels.chunks(channels) {
                color.extend_from_slice(&px[..colors]);
                alpha.push(px[colors]);
            }
            (color, alpha)
        } else {
            (pixels, Vec::new())
        };
        dict.push_str("/BitsPerComponent 8\n");
        dict.push_str(&self.colorspace_entry(image, if gray { "/DeviceGray" } else { "/DeviceRGB" }));
        let smask = has_alpha.then(|| if image.smask > 0 { image.smask } else { self.pdfnewobjnum() });
        if let Some(n) = smask {
            dict.push_str(&format!("/SMask {n} 0 R\n"));
        }
        self.pdf_out_large(dict.as_bytes());
        self.pdfbeginstream();
        self.pdf_out_large(&color);
        self.pdfendstream();
        if let Some(n) = smask {
            self.pdfbegindict(n, 0);
            self.pdf_out_large(
                format!(
                    "/Type /XObject\n/Subtype /Image\n/Width {}\n/Height {}\n/BitsPerComponent 8\n/ColorSpace /DeviceGray\n",
                    png.width, png.height
                )
                .as_bytes(),
            );
            self.pdfbeginstream();
            self.pdf_out_large(&alpha);
            self.pdfendstream();
        }
    }

    fn write_pdf_page(&mut self, image: &Image, page: i32, bbox: [f64; 4]) {
        if image.rotate != 0 {
            for b in format!(", page is rotated {} degrees", image.rotate).bytes() {
                self.printchar(b as i32);
            }
        }
        let data = image.data.clone();
        let doc = lopdf::Document::load_mem(&data).unwrap_or_else(|e| self.image_fail(&format!("{}: {e}", image.name)));
        let page_id = doc.get_pages()[&(page as u32)];
        let page_dict = doc.get_dictionary(page_id).unwrap().clone();
        let mut copier = Copier { doc: &doc, numbers: HashMap::new(), pending: Vec::new() };
        let mut out = Vec::new();
        out.extend_from_slice(b"/Type /XObject\n/Subtype /Form\n");
        let mut group_object = None;
        if let Ok(group) = page_dict.get(b"Group") {
            let n = if image.group_ref > 0 { image.group_ref } else { self.pdfnewobjnum() };
            out.extend_from_slice(format!("/Group {n} 0 R\n").as_bytes());
            let group = doc.dereference(group).map(|(_, o)| o.clone()).unwrap_or(lopdf::Object::Null);
            let mut body = Vec::new();
            copier.write(self, &mut body, &group);
            body.push(b'\n');
            group_object = Some((n, body));
        }
        let shown = if image.name.starts_with('/') || image.name.starts_with("./") {
            image.name.clone()
        } else {
            format!("./{}", image.name)
        };
        out.extend_from_slice(b"/PTEX.FileName ");
        copier.write(self, &mut out, &lopdf::Object::string_literal(shown.as_bytes().to_vec()));
        out.extend_from_slice(format!("\n/PTEX.PageNumber {page}\n").as_bytes());
        if let Ok(info) = doc.trailer.get(b"Info") {
            if info.as_reference().is_ok() {
                out.extend_from_slice(b"/PTEX.InfoDict ");
                copier.write(self, &mut out, info);
                out.push(b'\n');
            }
        }
        out.extend_from_slice(
            format!("/BBox [{} {} {} {}]\n", real(bbox[0]), real(bbox[1]), real(bbox[2]), real(bbox[3])).as_bytes(),
        );
        let [llx, lly, urx, ury] = bbox;
        let matrix = match image.rotate {
            90 => Some([0.0, -1.0, 1.0, 0.0, llx - lly, lly + urx]),
            180 => Some([-1.0, 0.0, 0.0, -1.0, llx + urx, lly + ury]),
            270 => Some([0.0, 1.0, -1.0, 0.0, llx + ury, lly - llx]),
            _ => None,
        };
        if let Some(m) = matrix {
            let m: Vec<String> = m.iter().map(|&v| real(v)).collect();
            out.extend_from_slice(format!("/Matrix [{}]\n", m.join(" ")).as_bytes());
        }
        if let Some(resources) = inherited(&doc, page_id, b"Resources") {
            out.extend_from_slice(b"/Resources ");
            copier.write(self, &mut out, &resources.clone());
            out.push(b'\n');
        }

        let streams: Vec<lopdf::Stream> = match page_dict.get(b"Contents") {
            Ok(contents) => match doc.dereference(contents).map(|(_, o)| o) {
                Ok(lopdf::Object::Stream(s)) => vec![s.clone()],
                Ok(lopdf::Object::Array(items)) => items
                    .iter()
                    .filter_map(|item| match doc.dereference(item).ok()?.1 {
                        lopdf::Object::Stream(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            },
            Err(_) => Vec::new(),
        };
        let decoded: Option<Vec<Vec<u8>>> = streams
            .iter()
            .map(|s| if s.dict.has(b"Filter") { s.decompressed_content().ok() } else { Some(s.content.clone()) })
            .collect();
        match decoded {
            Some(parts) => {
                self.pdf_out_large(&out);
                self.pdfbeginstream();
                for (k, part) in parts.iter().enumerate() {
                    if k > 0 {
                        self.pdf_out_large(b"\n");
                    }
                    self.pdf_out_large(part);
                }
                self.pdfendstream();
            }
            None => {
                let stream = &streams[0];
                for key in [b"Filter".as_slice(), b"DecodeParms".as_slice()] {
                    if let Ok(value) = stream.dict.get(key) {
                        Copier::name(&mut out, key);
                        out.push(b' ');
                        copier.write(self, &mut out, &value.clone());
                        out.push(b'\n');
                    }
                }
                let text = String::from_utf8_lossy(&out).into_owned();
                self.raw_stream(&text, &stream.content);
            }
        }
        if let Some((n, body)) = group_object {
            self.pdf_group_object(n, body);
        }
        copier.flush(self);
    }

    fn pdf_group_object(&mut self, n: i32, body: Vec<u8>) {
        self.pdfbeginobj(n, 2);
        self.pdf_out_large(&body);
        self.pdfendobj();
    }
}
