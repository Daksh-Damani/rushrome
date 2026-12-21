//! How much memory each tab uses.
//!
//! Pages run in the engine's own processes, so a tab's memory is the memory of
//! the process that renders it. Sites can share a process, so two tabs of the
//! same site may report the same process.
//!
//! - macOS: WebKit tells us the tab's process; we read its physical footprint
//!   (the "Memory" column of Activity Monitor).
//! - Windows: WebView2 lists its renderer processes and the frames in each; we
//!   read the process's private bytes (what Task Manager counts).
//! - Linux: WebKitGTK doesn't say which process runs a page, so no numbers.

use wry::WebView;

/// The process that renders `view`'s page, and the bytes it uses.
pub fn of_view(view: &WebView) -> Option<(u32, u64)> {
    let pid = imp::pid_of(view)?;
    Some((pid, imp::footprint(pid)?))
}

/// The process that renders `view`'s page.
pub fn pid_of(view: &WebView) -> Option<u32> {
    imp::pid_of(view)
}

/// Memory of a process by id (for the browser's own process).
pub fn of_pid(pid: u32) -> Option<u64> {
    imp::footprint(pid)
}

/// "312 MB", "1.4 GB".
pub fn format(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::{msg_send, sel};
    use wry::{WebView, WebViewExtMacOS};

    pub fn pid_of(view: &WebView) -> Option<u32> {
        let wk = view.webview();
        unsafe {
            // WebKit's SPI that Safari's own tools use; check it exists so a
            // future macOS without it just shows no number.
            let ok: bool = msg_send![&*wk, respondsToSelector: sel!(_webProcessIdentifier)];
            if !ok {
                return None;
            }
            let pid: i32 = msg_send![&*wk, _webProcessIdentifier];
            (pid > 0).then_some(pid as u32)
        }
    }

    pub fn footprint(pid: u32) -> Option<u64> {
        let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
        let r = unsafe {
            libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, &mut info as *mut _ as *mut libc::rusage_info_t)
        };
        (r == 0).then_some(info.ri_phys_footprint)
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        time::{Duration, Instant},
    };
    use webview2_com::{GetProcessExtendedInfosCompletedHandler, Microsoft::Web::WebView2::Win32::*};
    use windows::Win32::{
        Foundation::CloseHandle,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        },
    };
    use windows_core::{Interface, BOOL};
    use wry::{WebView, WebViewExtWindows};

    thread_local! {
        /// Main-frame id -> renderer process id, from the last process listing.
        static FRAMES: RefCell<HashMap<u32, u32>> = RefCell::new(HashMap::new());
        static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
    }

    pub fn pid_of(view: &WebView) -> Option<u32> {
        let webview = view.webview();
        let frame = unsafe {
            let w: ICoreWebView2_20 = webview.cast().ok()?;
            let mut id = 0;
            w.FrameId(&mut id).ok()?;
            id
        };
        // The listing is asynchronous: ask for a fresh one (at most twice a
        // second) and answer from the last one; the UI asks again every second.
        if ASKED.get().is_none_or(|t| t.elapsed() > Duration::from_millis(500)) {
            ASKED.set(Some(Instant::now()));
            refresh(&webview);
        }
        FRAMES.with(|m| m.borrow().get(&frame).copied())
    }

    fn refresh(webview: &ICoreWebView2) {
        unsafe {
            let Ok(env) = webview.cast::<ICoreWebView2_2>().and_then(|w| w.Environment()) else { return };
            let Ok(env) = env.cast::<ICoreWebView2Environment13>() else { return };
            let handler = GetProcessExtendedInfosCompletedHandler::create(Box::new(
                |result: windows_core::Result<()>, list: Option<ICoreWebView2ProcessExtendedInfoCollection>| {
                    result?;
                    let Some(list) = list else { return Ok(()) };
                    let mut map = HashMap::new();
                    let mut count = 0;
                    list.Count(&mut count)?;
                    for i in 0..count {
                        let info = list.GetValueAtIndex(i)?;
                        let process = info.ProcessInfo()?;
                        let mut kind = COREWEBVIEW2_PROCESS_KIND::default();
                        process.Kind(&mut kind)?;
                        if kind != COREWEBVIEW2_PROCESS_KIND_RENDERER {
                            continue;
                        }
                        let mut pid = 0;
                        process.ProcessId(&mut pid)?;
                        let frames = info.AssociatedFrameInfos()?.GetIterator()?;
                        let mut has = BOOL(0);
                        frames.HasCurrent(&mut has)?;
                        while has.as_bool() {
                            if let Ok(frame) = frames.GetCurrent()?.cast::<ICoreWebView2FrameInfo2>() {
                                let mut id = 0;
                                if frame.FrameId(&mut id).is_ok() {
                                    map.insert(id, pid as u32);
                                }
                            }
                            frames.MoveNext(&mut has)?;
                        }
                    }
                    FRAMES.with(|m| *m.borrow_mut() = map);
                    Ok(())
                },
            ));
            let _ = env.GetProcessExtendedInfos(&handler);
        }
    }

    pub fn footprint(pid: u32) -> Option<u64> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut counters = PROCESS_MEMORY_COUNTERS_EX {
                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                ..Default::default()
            };
            let ok = K32GetProcessMemoryInfo(
                process,
                &mut counters as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                counters.cb,
            )
            .as_bool();
            let _ = CloseHandle(process);
            ok.then_some(counters.PrivateUsage as u64)
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use wry::WebView;

    pub fn pid_of(_view: &WebView) -> Option<u32> {
        None
    }

    pub fn footprint(_pid: u32) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats() {
        assert_eq!(super::format(312 * 1024 * 1024), "312 MB");
        assert_eq!(super::format(1536 * 1024 * 1024), "1.5 GB");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_own_process() {
        assert!(super::of_pid(std::process::id()).unwrap() > 0);
    }
}
