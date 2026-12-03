//! Getting the typeset PDF out of the app: a save sheet, and dragging it into Finder or Mail.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The PDF of the last completed run, shared with the typesetter thread.
#[derive(Clone, Default)]
pub struct LastPdf(pub Arc<Mutex<Option<Arc<Vec<u8>>>>>);

impl LastPdf {
    pub fn set(&self, pdf: Arc<Vec<u8>>) {
        *self.0.lock().unwrap() = Some(pdf);
    }

    fn get(&self) -> Result<Arc<Vec<u8>>, String> {
        self.0.lock().unwrap().clone().ok_or_else(|| "There is no PDF yet".to_string())
    }
}

fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if matches!(c, '/' | ':' | '\\') { '-' } else { c }).collect();
    let clean = clean.trim();
    format!("{}.pdf", if clean.is_empty() { "document" } else { clean })
}

/// Asks where to save the PDF, as a sheet on the window, and writes it there.
#[tauri::command]
pub async fn export_pdf(name: String, window: tauri::WebviewWindow, pdf: tauri::State<'_, LastPdf>) -> Result<Option<String>, String> {
    let bytes = pdf.get()?;
    let Some(target) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_file_name(file_name(&name))
        .add_filter("PDF", &["pdf"])
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let path = target.path().to_path_buf();
    std::fs::write(&path, bytes.as_slice()).map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Starts dragging the PDF as a file; call while the mouse button is still down.
#[tauri::command]
pub fn drag_pdf(name: String, window: tauri::WebviewWindow, pdf: tauri::State<'_, LastPdf>) -> Result<(), String> {
    let bytes = pdf.get()?;
    let dir = std::env::temp_dir().join("Uberleaf");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file: PathBuf = dir.join(file_name(&name));
    std::fs::write(&file, bytes.as_slice()).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    {
        let view = window.ns_view().map_err(|e| e.to_string())? as usize;
        window
            .run_on_main_thread(move || {
                let _ = macos::start_drag(view as *mut std::ffi::c_void, &file);
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::RefCell;
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSView,
        NSWorkspace,
    };
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL};

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "UberleafPdfDragSource"]
        struct DragSource;

        unsafe impl NSObjectProtocol for DragSource {}

        unsafe impl NSDraggingSource for DragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn operation_mask(&self, _session: &NSDraggingSession, _context: NSDraggingContext) -> NSDragOperation {
                NSDragOperation::Copy
            }
        }
    );

    thread_local! {
        static SOURCE: RefCell<Option<Retained<DragSource>>> = const { RefCell::new(None) };
    }

    pub fn start_drag(view: *mut std::ffi::c_void, file: &Path) -> Option<()> {
        let mtm = MainThreadMarker::new()?;
        let view: &NSView = unsafe { view.cast::<NSView>().as_ref()? };
        let event = NSApplication::sharedApplication(mtm).currentEvent()?;
        let path = NSString::from_str(&file.to_string_lossy());
        let url = NSURL::fileURLWithPath(&path);
        let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), ProtocolObject::from_ref(&*url));
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
        let at = view.convertPoint_fromView(event.locationInWindow(), None);
        let frame = NSRect::new(NSPoint::new(at.x - 24.0, at.y - 24.0), NSSize::new(48.0, 48.0));
        let contents: &AnyObject = &icon;
        unsafe { item.setDraggingFrame_contents(frame, Some(contents)) };
        let source = SOURCE.with(|cell| {
            cell.borrow_mut().get_or_insert_with(|| unsafe { msg_send![DragSource::alloc(mtm), init] }).clone()
        });
        let items = NSArray::from_retained_slice(&[item]);
        view.beginDraggingSessionWithItems_event_source(&items, &event, ProtocolObject::from_ref(&*source));
        Some(())
    }
}
