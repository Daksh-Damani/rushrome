//! Small bits of each desktop platform that wry does not wrap: native file
//! dialogs and download progress.

use std::path::{Path, PathBuf};

/// A path in `dir` named `name` that does not exist yet ("a.zip", "a (1).zip", …).
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let name = if name.is_empty() { "download" } else { name };
    // "a.tar.gz" -> "a (1).tar.gz"; a leading dot is part of the name.
    let (stem, ext) = match name.char_indices().skip(1).find(|&(_, c)| c == '.') {
        Some((i, _)) => name.split_at(i),
        None => (name, ""),
    };
    let mut p = dir.join(name);
    let mut n = 1;
    while p.exists() {
        p = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    p
}

pub use imp::{forget_download, progress, save_file, pick_folder, track_downloads};

/// Prints the page with the system print dialog.
pub fn print(view: &wry::WebView) {
    #[cfg(target_os = "macos")]
    imp::print(view);
    #[cfg(not(target_os = "macos"))]
    let _ = view.print();
}

// ---- macOS ---------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod imp {
    /// WKWebView's print operation gets a view with no size, which prints
    /// blank pages (wry's `print` has this problem): give it the page's size.
    pub fn print(view: &WebView) {
        use objc2::{class, msg_send, runtime::{AnyObject, Sel}, sel};
        use objc2_foundation::NSRect;
        use wry::WebViewExtMacOS;
        let wk = view.webview();
        unsafe {
            let ok: bool = msg_send![&*wk, respondsToSelector: sel!(printOperationWithPrintInfo:)];
            if !ok {
                return;
            }
            let info: *mut AnyObject = msg_send![class!(NSPrintInfo), sharedPrintInfo];
            // Fit the page's width on the paper, like other browsers.
            let _: () = msg_send![info, setHorizontalPagination: 1isize];
            let _: () = msg_send![info, setVerticallyCentered: false];
            let op: *mut AnyObject = msg_send![&*wk, printOperationWithPrintInfo: info];
            if op.is_null() {
                return;
            }
            let print_view: *mut AnyObject = msg_send![op, view];
            let bounds: NSRect = msg_send![&*wk, bounds];
            let _: () = msg_send![print_view, setFrame: bounds];
            let window: *mut AnyObject = msg_send![&*wk, window];
            let _: () = msg_send![
                op,
                runOperationModalForWindow: window,
                delegate: std::ptr::null_mut::<AnyObject>(),
                didRunSelector: Option::<Sel>::None,
                contextInfo: std::ptr::null_mut::<std::ffi::c_void>()
            ];
        }
    }

    use objc2::{
        rc::Retained,
        runtime::{AnyClass, AnyObject, Imp, Sel},
        sel, MainThreadMarker,
    };
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
    use objc2_foundation::{NSProgressReporting, NSString, NSURL};
    use objc2_web_kit::WKDownload;
    use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, sync::OnceLock};
    use wry::WebView;

    thread_local! {
        static DOWNLOADS: RefCell<HashMap<String, Retained<WKDownload>>> = RefCell::new(HashMap::new());
    }
    static ORIGINAL: OnceLock<usize> = OnceLock::new();

    type Decide = unsafe extern "C-unwind" fn(&AnyObject, Sel, &WKDownload, *mut AnyObject, *mut AnyObject, *mut AnyObject);

    /// Wraps the download delegate's "where to save" method so we get hold of
    /// each `WKDownload`, whose `progress` wry does not expose.
    unsafe extern "C-unwind" fn decide(
        this: &AnyObject,
        sel: Sel,
        download: &WKDownload,
        response: *mut AnyObject,
        name: *mut AnyObject,
        handler: *mut AnyObject,
    ) {
        unsafe {
            if let Some(url) = download.originalRequest().and_then(|r| r.URL()).and_then(|u| u.absoluteString()) {
                let d = Retained::retain(download as *const WKDownload as *mut WKDownload);
                if let Some(d) = d {
                    DOWNLOADS.with(|m| m.borrow_mut().insert(url.to_string(), d));
                }
            }
            let original: Decide = std::mem::transmute(*ORIGINAL.get().unwrap());
            original(this, sel, download, response, name, handler);
        }
    }

    pub fn track_downloads(_view: &WebView) {
        if ORIGINAL.get().is_some() {
            return;
        }
        // wry registers its delegate class when the first webview is built.
        let Some(class) = AnyClass::get(c"WryDownloadDelegate") else { return };
        let sel = sel!(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:);
        let Some(method) = class.instance_method(sel) else { return };
        unsafe {
            let ours: Imp = std::mem::transmute(decide as Decide);
            let old = method.set_implementation(ours);
            let _ = ORIGINAL.set(old as usize);
        }
    }

    /// (bytes received, total bytes if known) of a running download.
    pub fn progress(url: &str) -> Option<(u64, Option<u64>)> {
        DOWNLOADS.with(|m| {
            let m = m.borrow();
            let p = m.get(url)?.progress();
            let total = p.totalUnitCount();
            Some((p.completedUnitCount().max(0) as u64, (total > 0).then_some(total as u64)))
        })
    }

    pub fn forget_download(url: &str) {
        DOWNLOADS.with(|m| m.borrow_mut().remove(url));
    }

    fn dir_url(dir: &Path) -> Retained<NSURL> {
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&dir.to_string_lossy()), true)
    }

    pub fn save_file(suggested: &Path) -> Option<PathBuf> {
        let mtm = MainThreadMarker::new()?;
        let panel = NSSavePanel::savePanel(mtm);
        if let Some(dir) = suggested.parent() {
            panel.setDirectoryURL(Some(&dir_url(dir)));
        }
        let name = suggested.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        panel.setCanCreateDirectories(true);
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        Some(PathBuf::from(panel.URL()?.path()?.to_string()))
    }

    pub fn pick_folder(start: &Path) -> Option<PathBuf> {
        let mtm = MainThreadMarker::new()?;
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseDirectories(true);
        panel.setCanChooseFiles(false);
        panel.setCanCreateDirectories(true);
        panel.setPrompt(Some(&NSString::from_str("Choose")));
        panel.setDirectoryURL(Some(&dir_url(start)));
        if panel.runModal() != NSModalResponseOK {
            return None;
        }
        Some(PathBuf::from(panel.URL()?.path()?.to_string()))
    }
}

// ---- Windows -------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod imp {
    use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}};
    use webview2_com::{take_pwstr, DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*};
    use windows::{
        core::{Interface, HSTRING, PWSTR},
        Win32::{
            System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
            UI::Shell::*,
        },
    };
    use wry::{WebView, WebViewExtWindows};

    thread_local! {
        static DOWNLOADS: RefCell<HashMap<String, ICoreWebView2DownloadOperation>> = RefCell::new(HashMap::new());
    }

    /// Listens for downloads of this webview so their progress can be read.
    pub fn track_downloads(view: &WebView) {
        unsafe {
            let Ok(wv) = view.webview().cast::<ICoreWebView2_4>() else { return };
            let handler = DownloadStartingEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let op = args.DownloadOperation()?;
                let mut uri = PWSTR::null();
                op.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                DOWNLOADS.with(|m| m.borrow_mut().insert(uri, op));
                Ok(())
            }));
            let mut token = Default::default();
            let _ = wv.add_DownloadStarting(&handler, &mut token);
        }
    }

    pub fn progress(url: &str) -> Option<(u64, Option<u64>)> {
        DOWNLOADS.with(|m| unsafe {
            let m = m.borrow();
            let op = m.get(url)?;
            let (mut got, mut total) = (0i64, 0i64);
            op.BytesReceived(&mut got).ok()?;
            let _ = op.TotalBytesToReceive(&mut total);
            Some((got.max(0) as u64, (total > 0).then_some(total as u64)))
        })
    }

    pub fn forget_download(url: &str) {
        DOWNLOADS.with(|m| m.borrow_mut().remove(url));
    }

    fn path_of(item: IShellItem) -> Option<PathBuf> {
        unsafe {
            let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            s.map(PathBuf::from)
        }
    }

    fn set_folder(dialog: &IFileDialog, dir: &Path) {
        unsafe {
            let dir = HSTRING::from(dir.as_os_str());
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&dir, None) {
                let _ = dialog.SetFolder(&item);
            }
        }
    }

    pub fn save_file(suggested: &Path) -> Option<PathBuf> {
        unsafe {
            let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            if let Some(dir) = suggested.parent() {
                set_folder(&dialog.cast().ok()?, dir);
            }
            if let Some(name) = suggested.file_name() {
                let _ = dialog.SetFileName(&HSTRING::from(name));
            }
            dialog.Show(None).ok()?;
            path_of(dialog.GetResult().ok()?)
        }
    }

    pub fn pick_folder(start: &Path) -> Option<PathBuf> {
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dialog.GetOptions().ok()?;
            dialog.SetOptions(opts | FOS_PICKFOLDERS).ok()?;
            set_folder(&dialog.cast().ok()?, start);
            dialog.Show(None).ok()?;
            path_of(dialog.GetResult().ok()?)
        }
    }
}

// ---- Linux ---------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod imp {
    use gtk::prelude::*;
    use std::{cell::RefCell, collections::{HashMap, HashSet}, path::{Path, PathBuf}};
    use webkit2gtk::{glib::object::ObjectType, Download, DownloadExt, URIRequestExt, WebContextExt, WebViewExt};
    use wry::{WebView, WebViewExtUnix};

    thread_local! {
        static DOWNLOADS: RefCell<HashMap<String, Download>> = RefCell::new(HashMap::new());
        static CONTEXTS: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    }

    pub fn track_downloads(view: &WebView) {
        let Some(ctx) = view.webview().context() else { return };
        let key = ctx.as_ptr() as usize;
        if !CONTEXTS.with(|c| c.borrow_mut().insert(key)) {
            return;
        }
        ctx.connect_download_started(|_, d| {
            if let Some(uri) = d.request().and_then(|r| r.uri()) {
                DOWNLOADS.with(|m| m.borrow_mut().insert(uri.to_string(), d.clone()));
            }
        });
    }

    pub fn progress(url: &str) -> Option<(u64, Option<u64>)> {
        DOWNLOADS.with(|m| {
            let m = m.borrow();
            let d = m.get(url)?;
            let got = d.received_data_length();
            let frac = d.estimated_progress();
            let total = (frac > 0.0 && got > 0).then(|| (got as f64 / frac) as u64);
            Some((got, total))
        })
    }

    pub fn forget_download(url: &str) {
        DOWNLOADS.with(|m| m.borrow_mut().remove(url));
    }

    fn run(title: &str, action: gtk::FileChooserAction, accept: &str, start: &Path, name: Option<&str>) -> Option<PathBuf> {
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some(title),
            None::<&gtk::Window>,
            action,
            &[("_Cancel", gtk::ResponseType::Cancel), (accept, gtk::ResponseType::Accept)],
        );
        let _ = dialog.set_current_folder(start);
        if let Some(n) = name {
            dialog.set_current_name(n);
            dialog.set_do_overwrite_confirmation(true);
        }
        let ok = dialog.run() == gtk::ResponseType::Accept;
        let path = dialog.filename();
        dialog.close();
        if ok { path } else { None }
    }

    pub fn save_file(suggested: &Path) -> Option<PathBuf> {
        let dir = suggested.parent().unwrap_or(Path::new("."));
        let name = suggested.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        run("Save File", gtk::FileChooserAction::Save, "_Save", dir, Some(&name))
    }

    pub fn pick_folder(start: &Path) -> Option<PathBuf> {
        run("Choose Download Folder", gtk::FileChooserAction::SelectFolder, "_Choose", start, None)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unique_names() {
        let dir = std::env::temp_dir().join(format!("rushrome-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::unique_path(&dir, "a.tar.gz"), dir.join("a.tar.gz"));
        std::fs::write(dir.join("a.tar.gz"), "").unwrap();
        assert_eq!(super::unique_path(&dir, "a.tar.gz"), dir.join("a (1).tar.gz"));
        assert_eq!(super::unique_path(&dir, ".env"), dir.join(".env"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
