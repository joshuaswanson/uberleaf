//! Where typeset text came from: every node remembers the input file, line and
//! column that were current when it was allocated, and each shipped page keeps
//! the positions of its glyph runs, so the PDF and the source can point at
//! each other.

use std::sync::Arc;

use crate::pdftex::{Tex, MEMMAX};
use crate::runtime::PArr;

const LINE_BITS: u32 = 28;
const COLUMN_BITS: u32 = 20;
const NO_COLUMN: u32 = (1 << COLUMN_BITS) - 1;
const SP_PER_BP: f64 = 65781.76;

fn pack(file: u32, line: u32, column: u32) -> u64 {
    (u64::from(file) << (LINE_BITS + COLUMN_BITS)) | (u64::from(line.min((1 << LINE_BITS) - 1)) << COLUMN_BITS) | u64::from(column.min(NO_COLUMN))
}

fn unpack(tag: u64) -> (u32, u32, u32) {
    let column = (tag & u64::from(NO_COLUMN)) as u32;
    let line = ((tag >> COLUMN_BITS) & ((1 << LINE_BITS) - 1)) as u32;
    let file = (tag >> (LINE_BITS + COLUMN_BITS)) as u32;
    (file, line, column)
}

/// Consecutive glyphs on one baseline that come from one source line, in TeX's
/// scaled points measured from the page's bottom-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub file: u32,
    pub line: u32,
    pub first_column: u32,
    pub last_column: u32,
    pub left: i32,
    pub right: i32,
    pub baseline: i32,
    pub size: i32,
}

#[derive(Clone, Default)]
pub struct SyncState {
    pub(crate) tags: PArr<u64>,
    files: Vec<String>,
    file_at_level: Vec<u32>,
    recording: Vec<bool>,
    page: Vec<Run>,
    pages: Vec<Arc<[Run]>>,
}

/// The source map of a finished run: file names and each page's glyph runs.
#[derive(Clone, Default)]
pub struct SyncIndex {
    pub files: Arc<Vec<String>>,
    pub pages: Vec<Arc<[Run]>>,
}

/// A spot in a source file.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceSpot {
    pub file: String,
    pub line: u32,
    pub column: Option<u32>,
    pub first_column: Option<u32>,
    pub last_column: Option<u32>,
}

/// A rectangle on a PDF page in PostScript points, with y going up from the bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct PageSpot {
    pub page: usize,
    pub left: f64,
    pub right: f64,
    pub bottom: f64,
    pub top: f64,
}

fn known(column: u32) -> Option<u32> {
    (column != NO_COLUMN).then_some(column)
}

impl SyncIndex {
    fn name(&self, file: u32) -> Option<&str> {
        self.files.get((file as usize).checked_sub(1)?).map(String::as_str)
    }

    /// The source of the glyph run nearest to a point on page `page` (1-based), in points.
    pub fn to_source(&self, page: usize, x: f64, y: f64) -> Option<SourceSpot> {
        let runs = self.pages.get(page.checked_sub(1)?)?;
        let (x, y) = (x * SP_PER_BP, y * SP_PER_BP);
        let distance = |run: &Run| {
            let size = f64::from(run.size.max(1));
            let dx = if x < f64::from(run.left) { f64::from(run.left) - x } else if x > f64::from(run.right) { x - f64::from(run.right) } else { 0.0 };
            let top = f64::from(run.baseline) + 0.75 * size;
            let bottom = f64::from(run.baseline) - 0.25 * size;
            let dy = if y > top { y - top } else if y < bottom { bottom - y } else { 0.0 };
            dx + 3.0 * dy
        };
        let run = runs.iter().filter(|r| self.name(r.file).is_some()).min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        let column = match (known(run.first_column), known(run.last_column)) {
            (Some(first), Some(last)) if run.right > run.left => {
                let share = ((x - f64::from(run.left)) / f64::from(run.right - run.left)).clamp(0.0, 1.0);
                Some(first + ((f64::from(last.saturating_sub(first))) * share).round() as u32)
            }
            (first, _) => first,
        };
        Some(SourceSpot {
            file: self.name(run.file)?.to_string(),
            line: run.line,
            column,
            first_column: known(run.first_column),
            last_column: known(run.last_column),
        })
    }

    /// Where a source position was typeset: the run on that line nearest the column, or
    /// failing that the run from the nearest earlier line of the same file.
    pub fn to_pdf(&self, file: &str, line: u32, column: Option<u32>) -> Option<PageSpot> {
        let wanted: Vec<u32> = (1..=self.files.len() as u32).filter(|&f| self.name(f) == Some(file)).collect();
        if wanted.is_empty() {
            return None;
        }
        let score = |run: &Run| -> (u32, u32) {
            let line_gap = if run.line <= line { line - run.line } else { 2 * (run.line - line) + 1 };
            let column_gap = match (column, known(run.first_column), known(run.last_column)) {
                (Some(c), Some(a), Some(_)) if c < a => a - c,
                (Some(c), Some(_), Some(b)) if c > b => c - b,
                (Some(_), Some(_), Some(_)) => 0,
                _ => NO_COLUMN,
            };
            (line_gap, column_gap)
        };
        let (page, run) = self
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, runs)| runs.iter().map(move |run| (page, run)))
            .filter(|(_, run)| wanted.contains(&run.file))
            .min_by_key(|(_, run)| score(run))?;
        let size = f64::from(run.size);
        Some(PageSpot {
            page: page + 1,
            left: f64::from(run.left) / SP_PER_BP,
            right: f64::from(run.right) / SP_PER_BP,
            bottom: (f64::from(run.baseline) - 0.25 * size) / SP_PER_BP,
            top: (f64::from(run.baseline) + 0.75 * size) / SP_PER_BP,
        })
    }
}

impl Tex {
    pub fn sync_index(&self) -> SyncIndex {
        let sync = &self.rt.ext.sync;
        SyncIndex { files: Arc::new(sync.files.clone()), pages: sync.pages.clone() }
    }

    fn current_tag(&self) -> u64 {
        let sync = &self.rt.ext.sync;
        let file = sync.file_at_level.get(self.inopen as usize).copied().unwrap_or(0);
        if file == 0 {
            return 0;
        }
        let input = &self.curinput;
        let reading_file = input.statefield != 0 && input.namefield > 17;
        let column = if reading_file { (input.locfield - input.startfield - 1).max(0) as u32 } else { NO_COLUMN };
        pack(file, self.line.max(0) as u32, column)
    }

    pub fn ext_synctag(&mut self, p: i32) {
        let tag = self.current_tag();
        let tags = &mut self.rt.ext.sync.tags;
        if tags.v.is_empty() {
            *tags = PArr::new(0, MEMMAX, 0);
        }
        tags.v[p as usize] = tag;
    }

    pub fn ext_synccopy(&mut self, target: i32, source: i32) {
        let tags = &mut self.rt.ext.sync.tags;
        if let Some(&tag) = tags.v.get(source as usize) {
            tags.v[target as usize] = tag;
        }
    }

    pub fn ext_syncfileopened(&mut self) {
        let name = self.name_of_file();
        let sync = &mut self.rt.ext.sync;
        let file = match sync.files.iter().position(|f| *f == name) {
            Some(index) => index as u32 + 1,
            None => {
                sync.files.push(name);
                sync.files.len() as u32
            }
        };
        let level = self.inopen as usize;
        if sync.file_at_level.len() <= level {
            sync.file_at_level.resize(level + 1, 0);
        }
        sync.file_at_level[level] = file;
    }

    pub fn ext_syncbeginship(&mut self, page: bool) {
        let sync = &mut self.rt.ext.sync;
        sync.recording.push(page);
        if page {
            sync.page.clear();
        }
    }

    pub fn ext_syncendship(&mut self, page: bool) {
        let sync = &mut self.rt.ext.sync;
        sync.recording.pop();
        if page {
            let runs: Arc<[Run]> = Arc::from(std::mem::take(&mut sync.page));
            let number = self.totalpages as usize;
            sync.pages.truncate(number);
            sync.pages.push(runs);
        }
    }

    pub fn ext_syncglyph(&mut self, p: i32, h: i32, v: i32, width: i32, f: i32) {
        if self.rt.ext.sync.recording.last() != Some(&true) {
            return;
        }
        let size = self.fontsize[f];
        let left = h - self.pdforiginh;
        let baseline = self.pdforiginv - v;
        let sync = &mut self.rt.ext.sync;
        let tag = sync.tags.v.get(p as usize).copied().unwrap_or(0);
        let (file, line, column) = unpack(tag);
        if file == 0 {
            return;
        }
        if let Some(last) = sync.page.last_mut() {
            let gap = left - last.right;
            if last.file == file && last.line == line && last.baseline == baseline && gap.abs() <= size / 8 {
                last.right = left + width;
                if column != NO_COLUMN {
                    if last.first_column == NO_COLUMN {
                        last.first_column = column;
                    }
                    last.last_column = column;
                }
                return;
            }
        }
        sync.page.push(Run { file, line, first_column: column, last_column: column, left, right: left + width, baseline, size });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_round_trip() {
        assert_eq!(unpack(pack(3, 1234, 56)), (3, 1234, 56));
        assert_eq!(unpack(pack(1, 7, NO_COLUMN)), (1, 7, NO_COLUMN));
    }
}
