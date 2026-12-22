//! Rushrome: a small, fast web browser written in Rust.
//!
//! It uses the web engine already on the system instead of shipping one:
//! WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux and the system
//! WebView on Android. That keeps the app a few megabytes in size.

mod adblock;
mod omnibox;
mod pages;
mod store;

#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
mod import;
#[cfg(not(target_os = "android"))]
mod native;
#[cfg(not(target_os = "android"))]
mod procmem;
#[cfg(target_os = "android")]
mod mobile;

/// Starts the browser and runs until the window closes.
pub fn run() {
    #[cfg(not(target_os = "android"))]
    desktop::run();
    #[cfg(target_os = "android")]
    mobile::run();
}

#[cfg(target_os = "android")]
fn _start_app() {
    // Never unwind across the JNI boundary.
    if std::panic::catch_unwind(run).is_err() {
        std::process::abort();
    }
}

/// JNI entry points called by wry's generated `Rust` Kotlin class (package com.rushrome.browser).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn start_app() {
    tao::android_binding!(com_rushrome, browser, Rust, wry::android_setup, _start_app);
    wry::android_binding!(com_rushrome, browser);
}
