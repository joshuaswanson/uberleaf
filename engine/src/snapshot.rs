//! Cheap copies of the engine state for resuming typesetting mid-document.
//!
//! Most of the state is the handful of huge fixed-size arrays TeX allocates
//! up front, of which a document touches only a known part, and most of that
//! part (the format's macros, fonts and patterns) never changes. A snapshot
//! clones the rest of the state and keeps the live array ranges as chunks,
//! sharing every chunk that is unchanged since the previous snapshot.

use std::mem::take;
use std::sync::Arc;

use crate::pdftex::{Tex, BUFSIZE, SAVESIZE};
use crate::runtime::{MemoryWord, PArr, TwoHalves};

const CHUNK: i32 = 4096;

/// A copy of the elements `from..to` of an array, in chunks aligned to
/// multiples of `CHUNK` so they line up from one snapshot to the next.
#[derive(Clone)]
struct Chunks<T> {
    from: i32,
    to: i32,
    chunks: Vec<Arc<[T]>>,
}

impl<T: Clone + PartialEq> Chunks<T> {
    fn bounds(from: i32, to: i32) -> impl Iterator<Item = (i32, i32)> {
        let first = from.div_euclid(CHUNK);
        let last = (to - 1).div_euclid(CHUNK);
        (first..=last).filter(move |_| to > from).map(move |k| ((k * CHUNK).max(from), ((k + 1) * CHUNK).min(to)))
    }

    fn capture(array: &PArr<T>, from: i32, to: i32, previous: Option<&Chunks<T>>) -> Chunks<T> {
        let chunks = Chunks::<T>::bounds(from, to)
            .map(|(a, b)| {
                let current = array.slice(a, b);
                match previous.and_then(|p| p.chunk_at(a, b)) {
                    Some(old) if &old[..] == current => old.clone(),
                    _ => Arc::from(current),
                }
            })
            .collect();
        Chunks { from, to, chunks }
    }

    fn chunk_at(&self, a: i32, b: i32) -> Option<&Arc<[T]>> {
        let (start, _) = Chunks::<T>::bounds(self.from, self.to).next()?;
        let index = (a.div_euclid(CHUNK) - start.div_euclid(CHUNK)) as usize;
        let chunk = self.chunks.get(index)?;
        let chunk_start = if index == 0 { self.from } else { a.div_euclid(CHUNK) * CHUNK };
        (chunk_start == a && chunk.len() as i32 == b - a).then_some(chunk)
    }

    fn restore(&self, array: &mut PArr<T>) {
        for ((a, b), chunk) in Chunks::<T>::bounds(self.from, self.to).zip(&self.chunks) {
            let target = array.slice_mut(a, b);
            if target != &chunk[..] {
                target.clone_from_slice(chunk);
            }
        }
    }

    fn len(&self) -> usize {
        (self.to - self.from).max(0) as usize
    }
}

#[derive(Clone)]
struct Ranges {
    mem_low: Chunks<MemoryWord>,
    mem_high: Chunks<MemoryWord>,
    fontinfo: Chunks<MemoryWord>,
    strpool: Chunks<u8>,
    strstart: Chunks<i32>,
    savestack: Chunks<MemoryWord>,
    buffer: Chunks<u8>,
    trie: Chunks<TwoHalves>,
    sync_low: Chunks<u64>,
    sync_high: Chunks<u64>,
}

struct Big {
    mem: PArr<MemoryWord>,
    fontinfo: PArr<MemoryWord>,
    strpool: PArr<u8>,
    strstart: PArr<i32>,
    savestack: PArr<MemoryWord>,
    buffer: PArr<u8>,
    trie: PArr<TwoHalves>,
    triec: PArr<u8>,
    trieo: PArr<u16>,
    triel: PArr<i32>,
    trier: PArr<i32>,
    triehash: PArr<i32>,
    trietaken: PArr<bool>,
    sync: PArr<u64>,
}

/// Where the engine puts the snapshots it takes after each shipped page.
pub type SnapshotSink = Arc<std::sync::Mutex<Vec<Snapshot>>>;

pub struct Snapshot {
    pub pages: i32,
    rest: Box<Tex>,
    ranges: Ranges,
}

impl Snapshot {
    /// How far the job had read into the input file `name` at this point.
    pub fn input_position(&self, name: &str) -> Option<i64> {
        self.rest.rt.input_position(name)
    }

    /// Whether the job had opened `name` for reading by this point.
    pub fn has_opened(&self, name: &str) -> bool {
        self.rest.rt.has_opened(name)
    }

    pub fn range_lengths(&self) -> [(&'static str, usize); 8] {
        let r = &self.ranges;
        [
            ("mem_low", r.mem_low.len()),
            ("mem_high", r.mem_high.len()),
            ("fontinfo", r.fontinfo.len()),
            ("strpool", r.strpool.len()),
            ("strstart", r.strstart.len()),
            ("savestack", r.savestack.len()),
            ("buffer", r.buffer.len()),
            ("trie", r.trie.len()),
        ]
    }
}

/// Tags only exist once the first node was allocated, so an empty array has no live range.
fn sync_end(tags: &PArr<u64>, end: i32) -> i32 {
    if tags.v.is_empty() { 0 } else { end }
}

impl Tex {
    fn take_big(&mut self) -> Big {
        Big {
            mem: take(&mut self.mem),
            fontinfo: take(&mut self.fontinfo),
            strpool: take(&mut self.strpool),
            strstart: take(&mut self.strstart),
            savestack: take(&mut self.savestack),
            buffer: take(&mut self.buffer),
            trie: take(&mut self.trie),
            triec: take(&mut self.triec),
            trieo: take(&mut self.trieo),
            triel: take(&mut self.triel),
            trier: take(&mut self.trier),
            triehash: take(&mut self.triehash),
            trietaken: take(&mut self.trietaken),
            sync: take(&mut self.rt.ext.sync.tags),
        }
    }

    fn put_big(&mut self, big: Big) {
        self.mem = big.mem;
        self.fontinfo = big.fontinfo;
        self.strpool = big.strpool;
        self.strstart = big.strstart;
        self.savestack = big.savestack;
        self.buffer = big.buffer;
        self.trie = big.trie;
        self.triec = big.triec;
        self.trieo = big.trieo;
        self.triel = big.triel;
        self.trier = big.trier;
        self.triehash = big.triehash;
        self.trietaken = big.trietaken;
        self.rt.ext.sync.tags = big.sync;
    }

    /// Saves the state, sharing unchanged chunks with `previous`. The trie
    /// construction arrays are left out: they only matter while INITEX reads
    /// `\patterns`, which never happens in a document run.
    pub fn snapshot(&mut self, previous: Option<&Snapshot>) -> Snapshot {
        let big = self.take_big();
        let rest = Box::new(self.clone());
        self.put_big(big);
        let p = previous.map(|s| &s.ranges);
        let buffer_end = (self.last.max(self.first).max(self.maxbufstack) + 2).min(BUFSIZE + 1);
        let ranges = Ranges {
            mem_low: Chunks::capture(&self.mem, 0, self.lomemmax + 1, p.map(|p| &p.mem_low)),
            mem_high: Chunks::capture(&self.mem, self.himemmin, self.memend + 1, p.map(|p| &p.mem_high)),
            fontinfo: Chunks::capture(&self.fontinfo, 0, self.fmemptr, p.map(|p| &p.fontinfo)),
            strpool: Chunks::capture(&self.strpool, 0, self.poolptr, p.map(|p| &p.strpool)),
            strstart: Chunks::capture(&self.strstart, 0, self.strptr + 2, p.map(|p| &p.strstart)),
            savestack: Chunks::capture(&self.savestack, 0, (self.maxsavestack + 7).min(SAVESIZE + 1), p.map(|p| &p.savestack)),
            buffer: Chunks::capture(&self.buffer, 0, buffer_end, p.map(|p| &p.buffer)),
            trie: Chunks::capture(&self.trie, 0, self.triemax + 1, p.map(|p| &p.trie)),
            sync_low: Chunks::capture(&self.rt.ext.sync.tags, 0, sync_end(&self.rt.ext.sync.tags, self.lomemmax + 1), p.map(|p| &p.sync_low)),
            sync_high: Chunks::capture(&self.rt.ext.sync.tags, sync_end(&self.rt.ext.sync.tags, self.himemmin), sync_end(&self.rt.ext.sync.tags, self.memend + 1), p.map(|p| &p.sync_high)),
        };
        Snapshot { pages: self.totalpages, rest, ranges }
    }

    pub fn restore(&mut self, snapshot: &Snapshot) {
        let big = self.take_big();
        *self = (*snapshot.rest).clone();
        self.put_big(big);
        let r = &snapshot.ranges;
        r.mem_low.restore(&mut self.mem);
        r.mem_high.restore(&mut self.mem);
        r.fontinfo.restore(&mut self.fontinfo);
        r.strpool.restore(&mut self.strpool);
        r.strstart.restore(&mut self.strstart);
        r.savestack.restore(&mut self.savestack);
        r.buffer.restore(&mut self.buffer);
        r.trie.restore(&mut self.trie);
        if !r.sync_low.chunks.is_empty() || !r.sync_high.chunks.is_empty() {
            if self.rt.ext.sync.tags.v.is_empty() {
                self.rt.ext.sync.tags = PArr::new(0, crate::pdftex::MEMMAX, 0);
            }
            r.sync_low.restore(&mut self.rt.ext.sync.tags);
            r.sync_high.restore(&mut self.rt.ext.sync.tags);
        }
    }

    /// The PDF of the pages shipped out so far, finished on a copy so this run carries on.
    pub fn pages_so_far(&self, pdf_name: &str) -> Option<Vec<u8>> {
        crate::runtime::install_quiet_jump_hook();
        let mut copy = self.clone();
        copy.rt.ext.snapshots = None;
        copy.rt.ext.page_hook = None;
        copy.rt.terminal_output.clear();
        let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| copy.closefilesandterminate()));
        if let Err(payload) = finished {
            payload.downcast_ref::<crate::runtime::JumpOut>()?;
        }
        copy.rt.vfs.files.get(pdf_name).map(|bytes| bytes.to_vec())
    }

    /// Continues typesetting from a restored snapshot to the end of the job.
    pub fn resume(&mut self) {
        crate::runtime::install_quiet_jump_hook();
        self.resuming = true;
        let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.maincontrol();
            self.finalcleanup();
        }));
        let mut entry = match first {
            Ok(()) => Tex::label_entry(9998),
            Err(payload) => match payload.downcast_ref::<crate::runtime::JumpOut>() {
                Some(jump) => Tex::label_entry(jump.0),
                None => std::panic::resume_unwind(payload),
            },
        };
        loop {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.main_body(entry)));
            match result {
                Ok(()) => break,
                Err(payload) => match payload.downcast_ref::<crate::runtime::JumpOut>() {
                    Some(jump) => entry = Tex::label_entry(jump.0),
                    None => std::panic::resume_unwind(payload),
                },
            }
        }
        self.rt.flush_terminal();
    }
}
