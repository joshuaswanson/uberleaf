use std::sync::{Arc, Mutex};

use serde::Serialize;
use uberleaf_tex::synctex::SyncIndex;

/// The source map of the latest typesetting run, readable while the next one runs.
#[derive(Clone, Default)]
pub struct SyncMap(Arc<Mutex<SyncIndex>>);

impl SyncMap {
    pub fn replace(&self, index: SyncIndex) {
        *self.0.lock().unwrap() = index;
    }

    fn get(&self) -> SyncIndex {
        self.0.lock().unwrap().clone()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSpot {
    file: String,
    line: u32,
    column: Option<u32>,
    first_column: Option<u32>,
    last_column: Option<u32>,
}

#[derive(Serialize)]
pub struct PageSpot {
    page: usize,
    left: f64,
    right: f64,
    bottom: f64,
    top: f64,
}

/// The source of the text at a point on a page, in PDF points from the bottom-left corner.
#[tauri::command]
pub fn sync_to_source(page: usize, x: f64, y: f64, map: tauri::State<'_, SyncMap>) -> Option<SourceSpot> {
    let spot = map.get().to_source(page, x, y)?;
    Some(SourceSpot {
        file: spot.file,
        line: spot.line,
        column: spot.column,
        first_column: spot.first_column,
        last_column: spot.last_column,
    })
}

/// Where a source position ended up in the PDF.
#[tauri::command]
pub fn sync_to_pdf(file: String, line: u32, column: Option<u32>, map: tauri::State<'_, SyncMap>) -> Option<PageSpot> {
    let spot = map.get().to_pdf(&file, line, column)?;
    Some(PageSpot { page: spot.page, left: spot.left, right: spot.right, bottom: spot.bottom, top: spot.top })
}
