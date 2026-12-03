//! State behind pdfTeX's color stacks, `\pdfsetmatrix` and `\pdfsave`, ported
//! from TeX Live's pdftexdir/utils.c.

const COLOR_DEFAULT: &[u8] = b"0 g 0 G";
const MAX_COLORSTACKS: usize = 32768;
const DIRECT_ALWAYS: i32 = 2;

#[derive(Clone)]
pub struct ColorStack {
    page_stack: Vec<Option<Vec<u8>>>,
    form_stack: Vec<Option<Vec<u8>>>,
    page_current: Option<Vec<u8>>,
    form_current: Option<Vec<u8>>,
    #[allow(dead_code)]
    form_init: Option<Vec<u8>>,
    literal_mode: i32,
    page_start: bool,
}

#[derive(Clone, Copy, Default)]
struct Matrix {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

#[derive(Clone, Copy)]
struct SavedPosition {
    h: i32,
    v: i32,
    matrix_depth: usize,
}

#[derive(Clone, Default)]
pub struct PageState {
    page_mode: bool,
    color_stacks: Vec<ColorStack>,
    matrices: Vec<Matrix>,
    positions: Vec<SavedPosition>,
    last_rect: (i32, i32, i32, i32),
    pub rect: (i32, i32, i32, i32),
}

/// What a color stack operation hands back to pdfTeX: the literal mode and,
/// for some operations, a string to put on the string pool.
pub struct ColorResult {
    pub literal_mode: i32,
    pub output: Option<Vec<u8>>,
}

fn non_empty(s: &[u8]) -> Option<Vec<u8>> {
    (!s.is_empty()).then(|| s.to_vec())
}

impl PageState {
    fn init_color_stacks(&mut self) {
        if self.color_stacks.is_empty() {
            self.color_stacks.push(ColorStack {
                page_stack: Vec::new(),
                form_stack: Vec::new(),
                page_current: Some(COLOR_DEFAULT.to_vec()),
                form_current: Some(COLOR_DEFAULT.to_vec()),
                form_init: Some(COLOR_DEFAULT.to_vec()),
                literal_mode: DIRECT_ALWAYS,
                page_start: true,
            });
        }
    }

    pub fn color_stacks_used(&mut self) -> i32 {
        self.init_color_stacks();
        self.color_stacks.len() as i32
    }

    pub fn new_color_stack(&mut self, init: &[u8], literal_mode: i32, page_start: bool) -> i32 {
        self.init_color_stacks();
        if self.color_stacks.len() == MAX_COLORSTACKS {
            return -1;
        }
        self.color_stacks.push(ColorStack {
            page_stack: Vec::new(),
            form_stack: Vec::new(),
            page_current: non_empty(init),
            form_current: non_empty(init),
            form_init: non_empty(init),
            literal_mode,
            page_start,
        });
        self.color_stacks.len() as i32 - 1
    }

    fn current_mut(&mut self, n: i32) -> (&mut Option<Vec<u8>>, &mut Vec<Option<Vec<u8>>>, i32) {
        let page_mode = self.page_mode;
        let stack = &mut self.color_stacks[n as usize];
        let mode = stack.literal_mode;
        if page_mode {
            (&mut stack.page_current, &mut stack.page_stack, mode)
        } else {
            (&mut stack.form_current, &mut stack.form_stack, mode)
        }
    }

    pub fn color_set(&mut self, n: i32, s: &[u8]) -> i32 {
        let (current, _, mode) = self.current_mut(n);
        *current = Some(s.to_vec());
        mode
    }

    pub fn color_current(&mut self, n: i32) -> ColorResult {
        let (current, _, literal_mode) = self.current_mut(n);
        ColorResult { literal_mode, output: current.clone() }
    }

    pub fn color_push(&mut self, n: i32, s: &[u8]) -> i32 {
        let (current, stack, mode) = self.current_mut(n);
        stack.push(current.take());
        *current = non_empty(s);
        mode
    }

    /// Pops a color; `None` output with a warning means the stack was empty.
    pub fn color_pop(&mut self, n: i32) -> Result<ColorResult, (i32, &'static str)> {
        let page_mode = self.page_mode;
        let (current, stack, literal_mode) = self.current_mut(n);
        let Some(top) = stack.pop() else {
            return Err((literal_mode, if page_mode { "page" } else { "form" }));
        };
        *current = top;
        Ok(ColorResult { literal_mode, output: current.clone() })
    }

    pub fn color_skip_page_start(&self, n: i32) -> i32 {
        let stack = &self.color_stacks[n as usize];
        match &stack.page_current {
            _ if !stack.page_start => 1,
            None => 0,
            Some(c) if c == COLOR_DEFAULT => 2,
            Some(_) => 0,
        }
    }

    pub fn shipout_begin(&mut self, shipping_page: bool) {
        self.positions.clear();
        self.page_mode = shipping_page;
    }

    pub fn unmatched_saves(&self) -> usize {
        self.positions.len()
    }

    pub fn save(&mut self, h: i32, v: i32) {
        let matrix_depth = if self.page_mode { self.matrices.len() } else { 0 };
        self.positions.push(SavedPosition { h, v, matrix_depth });
    }

    /// Returns a warning when the restore is unmatched or misplaced.
    pub fn restore(&mut self, h: i32, v: i32) -> Option<String> {
        let Some(saved) = self.positions.pop() else {
            return Some("\\pdfrestore: missing \\pdfsave".into());
        };
        if self.page_mode {
            self.matrices.truncate(saved.matrix_depth);
        }
        let (dh, dv) = (h - saved.h, v - saved.v);
        (dh != 0 || dv != 0).then(|| format!("Misplaced \\pdfrestore by ({}sp, {}sp)", dh as u32, dv as u32))
    }

    pub fn matrix_used(&self) -> bool {
        !self.matrices.is_empty()
    }

    pub fn set_matrix(&mut self, spec: &[u8], h: i32, v: i32) -> bool {
        if !self.page_mode {
            return true;
        }
        let text = String::from_utf8_lossy(spec);
        let values: Vec<f64> = text.split_whitespace().map_while(|t| t.parse().ok()).collect();
        if values.len() != 4 || text.split_whitespace().count() != 4 {
            return false;
        }
        let (a, b, c, d) = (values[0], values[1], values[2], values[3]);
        let (h, v) = (h as f64, v as f64);
        let x = Matrix { a, b, c, d, e: h * (1.0 - a) - v * c, f: v * (1.0 - d) - h * b };
        let z = match self.matrices.last() {
            Some(y) => Matrix {
                a: x.a * y.a + x.b * y.c,
                b: x.a * y.b + x.b * y.d,
                c: x.c * y.a + x.d * y.c,
                d: x.c * y.b + x.d * y.d,
                e: x.e * y.a + x.f * y.c + y.e,
                f: x.e * y.b + x.f * y.d + y.f,
            },
            None => x,
        };
        self.matrices.push(z);
        true
    }

    fn transform(&self, x: i32, y: i32) -> (i32, i32) {
        let m = self.matrices.last().unwrap();
        let round = |r: f64| (if r > 0.0 { r + 0.5 } else { r - 0.5 }) as i32;
        let (x, y) = (x as f64, y as f64);
        (round(x * m.a + y * m.c + m.e), round(x * m.b + y * m.d + m.f))
    }

    pub fn transform_rect(&mut self, llx: i32, lly: i32, urx: i32, ury: i32) {
        if !(self.page_mode && self.matrix_used()) {
            self.rect = (llx, lly, urx, ury);
            return;
        }
        self.last_rect = (llx, lly, urx, ury);
        let corners = [self.transform(llx, lly), self.transform(llx, ury), self.transform(urx, lly), self.transform(urx, ury)];
        let xs = corners.map(|c| c.0);
        let ys = corners.map(|c| c.1);
        self.rect = (*xs.iter().min().unwrap(), *ys.iter().min().unwrap(), *xs.iter().max().unwrap(), *ys.iter().max().unwrap());
    }

    pub fn recalculate(&mut self, urx: i32) {
        let (llx, lly, _, ury) = self.last_rect;
        self.transform_rect(llx, lly, urx, ury);
    }
}
