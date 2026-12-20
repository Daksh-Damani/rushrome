<p align="center"><img src="assets/icons/icon-128.png" width="96" alt="Rushrome logo"></p>
<h1 align="center">Rushrome</h1>
<p align="center">A small, fast web browser written in Rust, for macOS, Windows, Linux and Android.</p>

Rushrome doesn't ship its own browser engine. It uses the one already on your
system (WebKit on macOS, Edge WebView2 on Windows, WebKitGTK on Linux, the
system WebView on Android), so the app is about 1 MB on desktop and 2.4 MB on
Android, instead of hundreds of megabytes.

- [Install](#install)
- [User guide](#user-guide)
- [Android guide](#android-guide)
- [Performance and resource usage](#performance-and-resource-usage)
- [Building from source](#building-from-source)
- [Your data](#your-data)
- [Troubleshooting](#troubleshooting)
- [Project layout](#project-layout)

## Install

Every push to `main` is built for all platforms by GitHub Actions. Open the
latest run under **Actions › Build** and download the artifact for your system.

| System | Artifact | How to install |
|---|---|---|
| macOS (Apple Silicon) | `Rushrome-macos.zip` | Unzip and drag `Rushrome.app` to Applications. The app isn't notarized, so the first time, right-click it › **Open** › **Open**. |
| Windows 10/11 (x64) | `rushrome-windows-x64.exe` | Run it. No installer is needed; WebView2 is already part of Windows 10 and 11. |
| Linux (x64) | `rushrome-linux-x64.tar.gz` | Install WebKitGTK (`sudo apt install libwebkit2gtk-4.1-0`), unpack, run `./rushrome`. For a menu entry, move `rushrome` to `~/.local/bin`, `rushrome.png` to `~/.local/share/icons`, and `rushrome.desktop` to `~/.local/share/applications`. |
| Android 7+ | `app-arm64-v8a-release.apk` | Copy to your phone and open it; allow "install unknown apps" when asked. Use the `x86_64` APK only for emulators. |

You can also open pages straight from the command line:
`rushrome example.com "rust tutorials"` opens one tab per argument (a URL
or a search).

## User guide

### The window

```
┌───────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  [ Tab ✕ ][ Tab ✕ ]  +                                              │ ← tabs
│ ←  →  ⟳  ⌂  [ 🔒 Search Google or type a URL            ☆ ]  ☀ ↺ ▮ ⤓ </> ⚙ – │ ← toolbar
│ ★ Bookmark  ★ Bookmark  ★ Bookmark                                        │ ← bookmarks bar
├───────────────────────────────────────────────────────────────────────────┤
│                               web page                                    │
```

Toolbar buttons, left to right: back, forward, reload, new tab page, address
bar (with ☆ to bookmark), dark/light mode, history, bookmarks, downloads (shown
once you have downloaded something), developer tools, settings, minimize.

### Tabs

- **New tab**: the **+** button, or ⌘T / Ctrl+T.
- **Close a tab**: its **✕**, a middle-click on it, or ⌘W / Ctrl+W. Closing the last tab leaves you a fresh new tab.
- **Switch**: click a tab, or Ctrl+Tab / Ctrl+Shift+Tab.
- Links that try to open a new window open in a new tab instead.
- To save memory, only the 6 most recently used tabs stay loaded. Older ones keep their title and address and reload when you click them.

### Address bar and search

- Type an address (`github.com`, `localhost:3000`, `https://…`) or anything else to search it.
- As you type, a list shows matching pages from your history and bookmarks. Use ↑/↓ to choose one and Enter to open it, or click it.
- If you have been to a site before, it completes inline: type `git` and it fills in `github.com`. Keep typing to ignore it, or press Enter to go there.
- ⌘+Enter / Ctrl+Enter opens the result in a new tab. Esc closes the list.
- Suggestions come only from your own history and bookmarks on your device. Nothing you type is sent anywhere until you press Enter.

### Default search engine

Open **Settings** (⚙ or ⌘,) and pick Google, DuckDuckGo, Bing, Brave Search
or Ecosia. The address bar and the new tab page use your choice right away.

### Bookmarks

- **Add or remove**: the ☆ in the address bar, or ⌘D / Ctrl+D. It turns blue when the page is bookmarked.
- **Open**: the bookmarks bar under the toolbar, or the tiles on the new tab page. ⌘/Ctrl-click or middle-click opens in a new tab.
- **Manage**: the bookmarks button or ⌥⌘B opens `rushrome://bookmarks`, where you can search and delete bookmarks.

### History

The history button, ⌘Y or Ctrl+H opens `rushrome://history`. Visits are
grouped by day and searchable. Hover a row and click ✕ to remove it, or use
**Clear browsing data** to remove everything.

### Downloads

- Files that a site sends as downloads are saved to your **Downloads** folder. If a file with that name exists, a number is added, e.g. `report (1).pdf`.
- A message under the toolbar says when a download starts and finishes, and the download button pulses while it runs.
- The download button, ⌥⌘L or Ctrl+J opens `rushrome://downloads`, with **Open** and **Show in folder** for each finished file.

### Dark and light mode

The ☀/☾ button or ⇧⌘L / Ctrl+Shift+L switches between dark and light. In
**Settings › Appearance** you can also choose **Use system setting**. Websites
that support dark mode follow it too.

### Developer tools

The **</>** button, ⌥⌘I or Ctrl+Shift+I opens the inspector for the current
tab. You can also right-click any page and choose **Inspect Element**.

### Minimize, full screen and windows

Minimize with the – button, the window's own controls or ⌘M. On macOS, the
View menu has full screen, and double-clicking the empty space next to the
tabs zooms the window.

### Keyboard shortcuts

| Action | macOS | Windows / Linux |
|---|---|---|
| New tab | ⌘T | Ctrl+T |
| Close tab | ⌘W | Ctrl+W |
| Go to address bar | ⌘L | Ctrl+L |
| Reload | ⌘R | Ctrl+R |
| Back / forward | ⌘[ / ⌘] | toolbar buttons |
| Bookmark page | ⌘D | Ctrl+D |
| Bookmark manager | ⌥⌘B | toolbar button |
| History | ⌘Y | Ctrl+H |
| Downloads | ⌥⌘L | Ctrl+J |
| Dark / light mode | ⇧⌘L | Ctrl+Shift+L |
| Developer tools | ⌥⌘I | Ctrl+Shift+I |
| Next / previous tab | ⌃Tab / ⌃⇧Tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Settings | ⌘, | toolbar button |
| Minimize | ⌘M | window controls |

### Built-in pages

| Page | What it is |
|---|---|
| `rushrome://newtab` | Search box and your latest bookmarks |
| `rushrome://history` | Browsing history |
| `rushrome://bookmarks` | Bookmark manager |
| `rushrome://downloads` | Downloaded files |
| `rushrome://settings` | Search engine, appearance, clear history |

## Android guide

On Android an app gets a single full-screen web view, so Rushrome works a
little differently from desktop:

- **Toolbar** at the bottom: back, address, reload, tab count, and ⋮ menu. It slides away while you scroll down and comes back when you scroll up.
- **Address**: tap it to open a full-screen address page with suggestions from your history and bookmarks. Tap a suggestion or press Go.
- **Tabs**: tap the number to see all tabs. Tap one to switch, ✕ to close, **+** for a new tab. A tab you switch to loads its page again; tabs aren't all kept in memory.
- **Menu (⋮)**: new tab, forward, bookmark this page, bookmarks, history, downloads, dark/light mode, settings.
- **Back**: the system back gesture goes back a page.
- **Downloads** use Android's Download Manager: you get a notification, and files go to the Downloads folder (open them from the **Files** app).
- **Dark mode** changes the toolbar and built-in pages. Websites follow your phone's own theme.
- **Developer tools**: turn on USB debugging, connect the phone, and open `chrome://inspect` in Chrome on your computer.

## Performance and resource usage

All numbers below were measured on this project's own builds. Desktop: a
MacBook with Apple Silicon running macOS 26, release build. Android: the
Android Studio emulator (Medium Phone, API 36, arm64), release APK.

### Download and install size

| Platform | Size |
|---|---|
| macOS binary | **1.05 MB** |
| macOS `Rushrome.app` (binary + icon) | **1.9 MB** |
| Android APK, arm64 (phones) | **2.4 MB** |
| Android APK, x86_64 (emulators) | **2.5 MB** |

Windows and Linux builds are produced by CI; their sizes aren't measured yet.

For comparison, browsers that bundle their own engine are typically a few
hundred megabytes installed. Rushrome stays small because the engine is part
of the operating system, and because the release build is tuned for size
(`opt-level = "z"`, link-time optimization, one codegen unit, `panic = "abort"`,
stripped symbols).

### Memory and CPU (macOS)

Memory is each process's physical footprint as shown by `top` (the MEM
column), which is what macOS counts against you. Like Safari and Chrome,
pages run in separate WebKit processes, so the totals include them.

| Situation | Rushrome process | WebKit processes | Total | CPU when idle |
|---|---|---|---|---|
| 1 tab, new tab page | 20 MB | 67 MB (5 processes) | **≈ 87 MB** | 0 % |
| 5 sites open (example.com, Wikipedia, Hacker News, GitHub, rust-lang.org) | 25 MB | 378 MB (8 processes) | **≈ 403 MB** | 0 % |

- Most of the memory is the pages themselves; the heaviest single page in the 5-site test used 139 MB.
- The browser uses no CPU while idle: it sleeps until there is an event (`ControlFlow::Wait`), with no polling timers.
- Background tabs beyond the 6 most recently used are unloaded completely (their web process ends), so memory doesn't keep growing with tab count.

### Memory and start-up time (Android)

| Measurement | Result |
|---|---|
| Cold start (app process killed first), 3 runs | **0.9 s, 1.7 s, 1.7 s** |
| First start after the device boots (also starts the system WebView) | 4.4 s |
| App process memory, new tab page (PSS) | **73–85 MB** |
| WebView page process (PSS) | 71 MB |

Emulators tend to use more memory than real phones for graphics, so treat the
Android numbers as an upper estimate.

### Tips for using even less

- Close tabs you don't need: each open page has its own web process.
- Lower the number of tabs kept loaded by changing `MAX_LIVE_TABS` in `src/desktop.rs` (default 6).
- Heavy sites (video, web apps) cost the same in any browser that uses the same engine; Rushrome adds about 20–25 MB on top.

### How to measure it yourself

On macOS, with Rushrome running:
```bash
top -l 2 -s 2 -stats pid,mem,cpu,command -n 400 | grep -E "rushrome|WebKit"
```
WebKit processes from other apps (Mail, Safari) appear in that list too; the
ones started after Rushrome are its own.

On Android, with the phone or emulator connected:
```bash
adb shell am start -W -n com.rushrome.browser/.MainActivity
```
```bash
adb shell dumpsys meminfo com.rushrome.browser
```

## Building from source

You need [Rust](https://rustup.rs) 1.85 or newer.

**macOS** builds `dist/Rushrome.app`:
```bash
scripts/bundle-macos.sh
```

**Windows** (WebView2 ships with Windows 10 and 11):
```bash
cargo build --release
```

**Linux** needs WebKitGTK and GTK 3 (Debian/Ubuntu shown):
```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev
```
```bash
cargo build --release
```

**Android** needs the Android SDK and NDK, Java 17, and the Rust targets. The
APKs are written to `android/app/build/outputs/apk/release/`:
```bash
rustup target add aarch64-linux-android x86_64-linux-android
```
```bash
scripts/build-android.sh release
```
Release APKs are signed with the Android debug key so they install directly.
Add your own signing key in `android/app/build.gradle.kts` before publishing to
a store.

**Icons**: everything is generated from `assets/logo.svg`. After changing the
logo, regenerate them (needs `cargo install resvg`):
```bash
python3 scripts/make-icons.py
```

## Your data

History, bookmarks, downloads and settings are plain JSON files on your device:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/rushrome` |
| Windows | `%APPDATA%\rushrome` |
| Linux | `~/.local/share/rushrome` |
| Android | the app's private storage (removed when you uninstall) |

Rushrome has no accounts, sync, telemetry or crash reporting. The only
requests it makes are the pages you open, your searches to the engine you
chose, and the sites' own icons for tabs and bookmarks.

## Troubleshooting

- **macOS says the app can't be opened**: right-click it › **Open** › **Open** (once).
- **Windows: nothing happens on start**: install the [WebView2 runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (only needed on old Windows 10 installs).
- **Linux: error about `libwebkit2gtk-4.1`**: install WebKitGTK 4.1 (`libwebkit2gtk-4.1-0` on Debian/Ubuntu, `webkit2gtk4.1` on Fedora).
- **A site looks broken or says the browser is unsupported**: try it in Safari (macOS), Edge (Windows) or GNOME Web (Linux); Rushrome uses the same engine, so the result will be the same.
- **Start over**: quit Rushrome and delete the data folder listed above.

## Project layout

| Path | What it is |
|---|---|
| `src/desktop.rs` | Desktop browser: window, tabs, suggestions popup, downloads, menus |
| `src/mobile.rs` | Android browser |
| `src/omnibox.rs` | Address bar: URL vs search, suggestion ranking |
| `src/pages.rs` | Built-in `rushrome://` pages |
| `src/store.rs` | History, bookmarks, downloads and settings |
| `ui/chrome.html` | Desktop tab strip, toolbar and bookmarks bar |
| `ui/popup.html` | Address bar suggestions |
| `ui/mobile_toolbar.js` | Android toolbar |
| `assets/logo.svg` | The logo; `scripts/make-icons.py` renders every icon from it |
| `android/` | Android Gradle project |
| `.github/workflows/build.yml` | Builds macOS, Windows, Linux and Android on every push |
