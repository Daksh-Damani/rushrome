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

Download the latest version from the repository's **Releases** page. Each
push to `main` rebuilds the release for the current version. Linux builds
aren't in the release yet: get them from the latest run under
**Actions › Build** (the `rushrome-Linux` artifact).

| System | File | How to install |
|---|---|---|
| macOS (Apple Silicon) | `Rushrome-macos-arm64.dmg` (or the `.zip` with `Rushrome.app`) | Open the DMG and drag Rushrome to Applications. The app isn't notarized, so the first time macOS blocks it: open **System Settings › Privacy & Security** and click **Open Anyway**. |
| Windows 10/11 (x64) | `rushrome-windows-x64.exe` | Run it. No installer is needed; WebView2 is already part of Windows 10 and 11. |
| Linux (x64) | `rushrome-linux-x64.tar.gz` (from Actions) | Install WebKitGTK (`sudo apt install libwebkit2gtk-4.1-0`), unpack, run `./rushrome`. For a menu entry, move `rushrome` to `~/.local/bin`, `rushrome.png` to `~/.local/share/icons`, and `rushrome.desktop` to `~/.local/share/applications`. |
| Android 7+ | `rushrome-android.apk` | Works on every phone (64-bit and 32-bit ARM, and x86_64). Copy it to your phone and open it; allow "install unknown apps" when asked. The smaller `rushrome-android-arm64-v8a.apk` (most phones from 2017 on) and `-armeabi-v7a.apk` (older 32-bit phones) are there if you know which one you need. If a phone says the app "isn't compatible", it was given the wrong one of those: use `rushrome-android.apk`. |

You can also open pages straight from the command line:
`rushrome example.com "rust tutorials"` opens one tab per argument (a URL
or a search).

## User guide

### The window

```
┌───────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  [ Tab ✕ ][ Tab ✕ ]  +                                              │ ← tabs
│ ←  →  ⟳  ⌂  [ 🔒 Search Google or type a URL     110% 🛡 ☆ ]  ☀ ↺ ▮ ⤓ </> ⚙ ⋮ – │ ← toolbar
│ ★ Bookmark  ★ Bookmark  ★ Bookmark                     (or the find bar) │ ← bookmarks bar
├───────────────────────────────────────────────────────────────────────────┤
│                               web page                                    │
```

Toolbar buttons, left to right: back, forward, reload, home, address bar,
dark/light mode, history, bookmarks, downloads (shown once you have downloaded
something), developer tools, settings, the ⋮ menu, minimize.

Inside the address bar: the page's zoom level (only when it isn't 100%; click
to reset), the 🛡 ad blocker shield, and ☆ to bookmark.

The **⋮ menu** has: new tab, new window, new private window, reopen closed
tab, history, downloads, bookmarks, find in page, zoom, allow/block ads on
this site, developer tools and settings.

### Tabs

- **New tab**: the **+** button, or ⌘T / Ctrl+T.
- **Close a tab**: its **✕**, a middle-click on it, or ⌘W / Ctrl+W. Closing the last tab of a window closes the window, and closing the last tab of the last window quits Rushrome.
- **Reopen a closed tab**: ⇧⌘T / Ctrl+Shift+T, or **⋮ › Reopen closed tab**. Press it again to go further back (up to 25 tabs). Tabs from a window you closed come back too.
- **Reorder**: drag a tab left or right along the tab strip.
- **Switch**: click a tab, Ctrl+Tab / Ctrl+Shift+Tab, or ⌘1–⌘8 / Ctrl+1–Ctrl+8 for the first eight tabs and ⌘9 / Ctrl+9 for the last one.
- **Tab menu**: right-click a tab for New tab to the right, Reload, Duplicate, Pin, Mute site, Close, Close other tabs, Close tabs to the right and Reopen closed tab.
- **Pin a tab** (tab menu › Pin): it shrinks to its icon, moves to the left and stays there after a restart. Close other tabs leaves pinned tabs open.
- **Sound**: a speaker shows on tabs playing sound. Click it to mute that tab (it turns red); click again to unmute. Muting lasts while you browse in that tab.
- **Restore after restart**: by default Rushrome reopens the windows and tabs you had open when you quit. Only the tab you were on loads straight away; the others load when you click them, so start-up stays fast. Change this in **Settings › On start-up**.
- Links that try to open a new window open in a new tab instead.
- **See a tab's memory**: rest the pointer on a tab. A card shows its title, address and how much memory it uses right now (updated every second). Tabs of the same site can share one process; the card says so. (macOS and Windows; Linux's engine doesn't report it.)
- To save memory, only the 6 most recently used tabs stay loaded, and **memory saver** puts tabs you haven't looked at for 30 minutes to sleep (see below). A sleeping tab keeps its title and address and reloads when you click it.

### Memory saver and task manager

- **Memory saver**: background tabs you haven't opened for a while are put to sleep, which frees all their memory. Tabs playing sound or video stay awake, and private windows are never touched (sleeping would sign you out). Choose the time in **Settings › Memory saver** (5 minutes to 2 hours, or never; default 30 minutes).
- **Task manager**: **⋮ › Task manager** (or **View › Task Manager** on macOS, or `rushrome://tasks`) lists every tab with its memory, updated every two seconds, plus the browser's own share and the total. **Sleep** frees a tab's memory now, **Close** closes it, **Show** switches to it.
- **Why a video tab is big**: a 4K or 8K video keeps several decoded frames in memory (one 4K frame is about 33 MB; HDR and high frame rates need more). That memory belongs to the engine's video player, the same one Safari uses, and is freed when the video stops or the tab sleeps. Rushrome's own share stays around 20–50 MB.

### Address bar and search

- Type an address (`github.com`, `localhost:3000`, `https://…`) or anything else to search it.
- As you type, a list shows matching pages from your history and bookmarks. Use ↑/↓ to choose one and Enter to open it, or click it.
- If you have been to a site before, it completes inline: type `git` and it fills in `github.com`. Keep typing to ignore it, or press Enter to go there.
- ⌘+Enter / Ctrl+Enter opens the result in a new tab. Esc closes the list.
- The icon at the left shows the connection: a lock for secure (`https`) pages, and a red **Not secure** for plain `http` pages, where what you send could be read by others.
- Suggestions come only from your own history and bookmarks on your device. Nothing you type is sent anywhere until you press Enter.

### Windows and private windows

- **New window**: ⌘N / Ctrl+N or **⋮ › New window**.
- **New private window**: ⇧⌘N / Ctrl+Shift+N or **⋮ › New private window**. Private windows are dark purple and say **Private** in the tab strip.
- In a private window, pages are **not** added to history, cookies and site data are thrown away when the tab closes, tabs aren't restored after a restart, and downloads are shown in the downloads list only until you quit (the files themselves stay in your Downloads folder).
- Private browsing hides your activity from other people using this device. It doesn't hide it from the sites you visit, your employer or your internet provider.
- On macOS and Linux each private tab has its own cookies, so signing in to a site in one private tab doesn't sign you in to it in another. On Windows, private tabs share their cookies until the last private window closes.
- Tabs in private windows are never unloaded to save memory (that would sign you out of their sites).

### Find in page

⌘F / Ctrl+F (or **⋮ › Find in page**) opens the find bar where the bookmarks
bar is. Every match is highlighted in yellow and the current one in orange,
with a count such as `3 of 12`. Enter or ⌘G / Ctrl+G goes to the next match,
Shift+Enter or ⇧⌘G / Ctrl+Shift+G to the previous one, and Esc closes it.

### Zoom

⌘+ / Ctrl++ zooms in, ⌘− / Ctrl+− zooms out, and ⌘0 / Ctrl+0 goes back to
100% (also in the ⋮ menu). Each tab keeps its own zoom level, from 25% to 500%.
When a tab isn't at 100%, the level is shown in the address bar; click it to
reset.

### Ad and tracker blocking

Rushrome blocks ads and trackers out of the box, using a built-in list of
about 140 ad networks, analytics and tracking services
(`assets/adblock/blocklist.txt`). It blocks them only when another site loads
them: if you go to one of those sites yourself, it works normally.

- The 🛡 shield in the address bar is blue while blocking is on for the site. Click it (or **⋮ › Allow ads on this site**) to allow ads on a site that doesn't work properly or that you want to support. Click again to block them again.
- **Settings › Ad & tracker blocking** turns blocking off everywhere and lists the sites where you've allowed ads.
- On macOS and Linux, blocking uses the engine's own content blocker (the one Safari content-blocker extensions use). On Windows and Android, Rushrome checks each request against the list before it leaves. Either way it adds no noticeable memory or CPU use, and pages usually load faster with fewer requests.

### Default search engine

Open **Settings** (⚙ or ⌘,) and pick Google, DuckDuckGo, Bing, Brave Search
or Ecosia. The address bar and the new tab page use your choice right away.

### Bookmarks

- **Add or remove**: the ☆ in the address bar, or ⌘D / Ctrl+D. It turns blue when the page is bookmarked.
- **Open**: the bookmarks bar under the toolbar, or the tiles on the new tab page. ⌘/Ctrl-click or middle-click opens in a new tab.
- **Manage**: the bookmarks button or ⌥⌘B opens `rushrome://bookmarks`, where you can search and delete bookmarks.
- **Import from another browser**: **Settings › Import bookmarks** lists the browsers found on this computer (Chrome, Brave, Edge, Arc, Vivaldi, Chromium). Folders are flattened and bookmarks you already have are skipped. Firefox and Safari aren't supported yet.

### History

The history button, ⌘Y or Ctrl+H opens `rushrome://history`. Visits are
grouped by day and searchable. Hover a row and click ✕ to remove it.

To remove more at once, go to **Settings › Clear browsing data**. Choose a time
range (last hour, last 24 hours, last 7 days, last 4 weeks, or all time) and
what to clear:

- **Browsing history** from that time range.
- **Download list** entries from that time range. The files stay on disk.
- **Cookies, site data and cached files**. This signs you out of most sites. The engines can only clear this all at once, so it ignores the time range.

### Downloads

- Files that a site sends as downloads are saved to your **Downloads** folder. If a file with that name exists, a number is added, e.g. `report (1).pdf`.
- **Choose another folder** in **Settings › Downloads › Location › Change**.
- **Ask where to save each file**: turn this on in **Settings › Downloads**, and a save dialog opens for every download, so you can choose the name and folder. Cancel the dialog to cancel the download.
- **Progress**: a message under the toolbar says when a download starts and finishes. While it runs, the download button shows a ring that fills up. `rushrome://downloads` shows a progress bar for each download, e.g. `42% · 12.4 MB of 29.5 MB`. If the site doesn't send the file size, it shows how much has arrived so far.
- The download button, ⌥⌘L or Ctrl+J opens `rushrome://downloads`, with **Open** and **Show in folder** for each finished file.

### Dark and light mode

The ☀/☾ button or ⇧⌘L / Ctrl+Shift+L switches between dark and light. In
**Settings › Appearance** you can also choose **Use system setting**. Websites
that support dark mode follow it too.

### Developer tools

The **</>** button, ⌥⌘I or Ctrl+Shift+I opens the inspector for the current
tab. You can also right-click any page and choose **Inspect Element**.

### Start-up and home page

**Settings › On start-up** chooses what opens when you start Rushrome:

- **Continue where you left off** (the default): your windows and tabs from last time.
- **Open the New Tab page**.
- **Open the home page**: the page in **Settings › Home page**.

**Settings › Home page** is also where the ⌂ button goes. Leave it empty to use
the New Tab page.

### Minimize, full screen and windows

Minimize with the – button, the window's own controls or ⌘M. On macOS, the
View menu has full screen, and double-clicking the empty space next to the
tabs zooms the window.

### Keyboard shortcuts

| Action | macOS | Windows / Linux |
|---|---|---|
| New tab | ⌘T | Ctrl+T |
| New window | ⌘N | Ctrl+N |
| New private window | ⇧⌘N | Ctrl+Shift+N |
| Close tab | ⌘W | Ctrl+W |
| Reopen closed tab | ⇧⌘T | Ctrl+Shift+T |
| Find in page | ⌘F | Ctrl+F |
| Next / previous match | ⌘G / ⇧⌘G | Ctrl+G / Ctrl+Shift+G |
| Zoom in / out / reset | ⌘+ / ⌘− / ⌘0 | Ctrl++ / Ctrl+− / Ctrl+0 |
| Go to address bar | ⌘L | Ctrl+L |
| Reload | ⌘R | Ctrl+R |
| Print | ⌘P | Ctrl+P |
| Back / forward | ⌘[ / ⌘] | toolbar buttons |
| Bookmark page | ⌘D | Ctrl+D |
| Bookmark manager | ⌥⌘B | toolbar button |
| History | ⌘Y | Ctrl+H |
| Downloads | ⌥⌘L | Ctrl+J |
| Dark / light mode | ⇧⌘L | Ctrl+Shift+L |
| Developer tools | ⌥⌘I | Ctrl+Shift+I |
| Next / previous tab | ⌃Tab / ⌃⇧Tab | Ctrl+Tab / Ctrl+Shift+Tab |
| Tab 1–8 / last tab | ⌘1–⌘8 / ⌘9 | Ctrl+1–Ctrl+8 / Ctrl+9 |
| Settings | ⌘, | toolbar button |
| Minimize | ⌘M | window controls |

### Built-in pages

| Page | What it is |
|---|---|
| `rushrome://newtab` | Search box and your latest bookmarks |
| `rushrome://history` | Browsing history |
| `rushrome://bookmarks` | Bookmark manager |
| `rushrome://downloads` | Downloaded files |
| `rushrome://settings` | Start-up, home page, search engine, appearance, downloads, memory saver, bookmark import, ad blocking, clear browsing data |
| `rushrome://tasks` | Task manager: memory of each tab and of the browser |

## Android guide

On Android an app gets a single full-screen web view, so Rushrome works a
little differently from desktop:

- **Toolbar** at the bottom: back, address, reload, tab count, and ⋮ menu. It slides away while you scroll down and comes back when you scroll up.
- **Address**: tap it to open a full-screen address page with suggestions from your history and bookmarks. Tap a suggestion or press Go.
- **Tabs**: tap the number to see all tabs. Tap one to switch, ✕ to close, **+** for a new tab. A tab you switch to loads its page again; tabs aren't all kept in memory.
- **Menu (⋮)**: new tab, reopen closed tab, forward, find in page, bookmark this page, bookmarks, history, downloads, allow/block ads on this site, dark/light mode, settings.
- **Find in page**: **⋮ › Find in page** turns the toolbar into a search box with the match count and up/down arrows.
- **Zoom**: pinch with two fingers, as in any Android browser.
- **Tabs are restored** when you open the app again, like on desktop (change it in **Settings › On start-up**).
- **Ad and tracker blocking** works the same as on desktop, with the same list and settings.
- **Private windows** aren't available on Android yet, because Android gives an app one shared set of cookies for all its web views.
- **Back**: the system back gesture goes back a page.
- **Downloads** use Android's Download Manager: its notification shows the progress, and files go to the Downloads folder (open them from the **Files** app).
- **Dark mode** changes the toolbar and built-in pages. Websites follow your phone's own theme.
- **Developer tools**: turn on USB debugging, connect the phone, and open `chrome://inspect` in Chrome on your computer.

## Performance and resource usage

All numbers below were measured on this project's own builds. Desktop: a
MacBook with Apple Silicon running macOS 26, release build. Android: the
Android Studio emulator (Medium Phone, API 36, arm64), release APK.

### Download and install size

| Platform | Size |
|---|---|
| macOS binary | **1.1 MB** |
| macOS `Rushrome.app` (binary + icon) | **2.0 MB** |
| Android APK, all phones (`rushrome-android.apk`) | **5.4 MB** |
| Android APK, 64-bit ARM only | **2.4 MB** |
| Android APK, 32-bit ARM only | **1.9 MB** |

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
| 1 tab, new tab page | 22 MB | 64 MB (4 processes) | **≈ 86 MB** | 0 % |
| 5 sites open (example.com, Wikipedia, Hacker News, GitHub, rust-lang.org) | 25 MB | 378 MB (8 processes) | **≈ 403 MB** | 0 % |

- Most of the memory is the pages themselves; the heaviest single page in the 5-site test used 139 MB.
- The browser uses no CPU while idle: it sleeps until there is an event (`ControlFlow::Wait`), with no polling timers.
- Background tabs beyond the 6 most recently used are unloaded completely (their web process ends), so memory doesn't keep growing with tab count. Memory saver also puts tabs to sleep after 30 minutes unused.
- To see live numbers, open **⋮ › Task manager** or rest the pointer on a tab.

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
- Set **Settings › Memory saver** to 5 or 15 minutes.
- For long videos, a lower quality (1080p instead of 4K) uses a fraction of the memory.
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

Every system needs **Rust 1.85 or newer** (install it from
[rustup.rs](https://rustup.rs); on Windows pick the default MSVC toolchain) and
**git**. Get the code first:
```bash
git clone https://github.com/Daksh-Damani/rushrome.git
```
```bash
cd rushrome
```
Run every command below from that `rushrome` folder. `cargo test` runs the
unit tests on any desktop system.

### Linux

Rushrome uses the system's WebKitGTK engine, so install it and GTK 3 with
their development files, plus a C compiler and `pkg-config`.

Debian, Ubuntu 22.04 or newer, Linux Mint, Pop!_OS:
```bash
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev
```
Fedora:
```bash
sudo dnf install gcc pkgconf-pkg-config webkit2gtk4.1-devel gtk3-devel
```
Arch Linux, Manjaro, EndeavourOS:
```bash
sudo pacman -S --needed base-devel webkit2gtk-4.1 gtk3
```

Then build and run it:
```bash
cargo build --release
```
```bash
./target/release/rushrome
```

To install it for your user, with a menu entry and icon:
```bash
install -Dm755 target/release/rushrome ~/.local/bin/rushrome
```
```bash
install -Dm644 assets/icons/icon-256.png ~/.local/share/icons/rushrome.png
```
```bash
install -Dm644 packaging/rushrome.desktop ~/.local/share/applications/rushrome.desktop
```
Make sure `~/.local/bin` is on your `PATH`. On another computer the browser
needs only the engine itself (`libwebkit2gtk-4.1-0` on Debian/Ubuntu,
`webkit2gtk4.1` on Fedora, `webkit2gtk-4.1` on Arch), not the `-dev` packages.

Notes for Linux:
- Older systems with only `libwebkit2gtk-4.0` (Ubuntu 20.04 and earlier) aren't supported.
- The tab memory card and task manager show no numbers on Linux: WebKitGTK doesn't say which process runs a page.

### macOS

Install Apple's command line tools (once):
```bash
xcode-select --install
```
Build `dist/Rushrome.app` (and `dist/Rushrome.dmg` with `--dmg`):
```bash
scripts/bundle-macos.sh --dmg
```
Open `dist/Rushrome.dmg` and drag Rushrome to Applications, or run the app from
`dist/` directly. This works on Apple Silicon and Intel Macs: it builds for the
Mac you run it on. (The downloads on the Releases page are Apple Silicon only.)

### Windows

1. Install **Visual Studio Build Tools** with the **Desktop development with
   C++** workload (it provides the MSVC compiler and the Windows SDK that Rust
   needs). Visual Studio Community with the same workload works too.
2. Install Rust from [rustup.rs](https://rustup.rs) and accept the default
   (`x86_64-pc-windows-msvc`).
3. In a new terminal (PowerShell or Command Prompt), in the `rushrome` folder:
```bash
cargo build --release
```
The browser is `target\release\rushrome.exe`, a single file with the icon
built in; copy it anywhere. It uses Microsoft Edge WebView2, which is part of
Windows 10 and 11. On a system without it, install the free **WebView2
Runtime** ("Evergreen") from Microsoft.

### Android

The Android app can be built on macOS or Linux. You need:
- **Java 17** (for example `sudo apt install openjdk-17-jdk`, or `brew install openjdk@17`).
- The **Android SDK** with **Platform 35** and the **NDK**. The easiest way is Android Studio's SDK Manager. With only the command-line tools: `sdkmanager "platforms;android-35" "build-tools;35.0.0" "ndk;27.2.12479018"`.
- `ANDROID_HOME` set to the SDK folder if it isn't in the default place (`~/Library/Android/sdk` on macOS). The newest NDK inside it is used, or set `NDK_HOME`.
- The Rust targets for each phone CPU type:
```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```
Then build:
```bash
scripts/build-android.sh release
```
The APKs are written to `android/app/build/outputs/apk/release/`:
`app-universal-release.apk` works on every phone; the others are smaller
single-CPU builds. To install on a phone with USB debugging on:
```bash
adb install -r android/app/build/outputs/apk/release/app-universal-release.apk
```
Release APKs are signed with the Android debug key so they install directly.
Add your own signing key in `android/app/build.gradle.kts` before publishing to
a store. An APK signed with a different key won't install over an existing
copy: uninstall the old one first.

### Releases

**Publishing a release**: set the version in `Cargo.toml` (and
`versionName`/`versionCode` in `android/app/build.gradle.kts`), commit and push
to `main`. GitHub Actions builds every platform and publishes release
`v<version>` (creating its tag) with the macOS DMG and zip, the Windows `.exe`
and the Android APKs. Pushing again without changing the version replaces that
release's files. For a local DMG: `scripts/bundle-macos.sh --dmg`.

**Icons**: everything is generated from `assets/logo.svg`. After changing the
logo, regenerate them (needs `cargo install resvg`):
```bash
python3 scripts/make-icons.py
```

## Your data

History, bookmarks, downloads, settings and your open tabs (`session.json`)
are plain JSON files on your device:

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
- **A site doesn't work properly**: try allowing ads on it with the 🛡 shield. Some sites break when their trackers are blocked.
- **Start over**: quit Rushrome and delete the data folder listed above.
- **A separate profile**: set `RUSHROME_DATA_DIR` to another folder before starting Rushrome (for example `RUSHROME_DATA_DIR=~/rushrome-test rushrome`), and it uses that folder for all its data instead.

## Project layout

| Path | What it is |
|---|---|
| `src/desktop.rs` | Desktop browser: windows, tabs, private windows, suggestions and ⋮ menu popup, find, zoom, downloads, menus |
| `src/adblock.rs` | Ad and tracker blocker, using each engine's own content blocker |
| `src/native.rs` | Native save/folder dialogs and download progress, per platform |
| `src/import.rs` | Bookmark import from Chrome-family browsers |
| `src/procmem.rs` | Memory used by each tab's process (hover card, task manager) |
| `src/mobile.rs` | Android browser |
| `src/omnibox.rs` | Address bar: URL vs search, suggestion ranking |
| `src/pages.rs` | Built-in `rushrome://` pages |
| `src/store.rs` | History, bookmarks, downloads and settings |
| `ui/chrome.html` | Desktop tab strip, toolbar and bookmarks bar |
| `ui/popup.html` | Address bar suggestions and the ⋮ menu |
| `ui/find.js` | Find in page (desktop and Android) |
| `assets/adblock/blocklist.txt` | Ad and tracker domains |
| `ui/mobile_toolbar.js` | Android toolbar |
| `assets/logo.svg` | The logo; `scripts/make-icons.py` renders every icon from it |
| `android/` | Android Gradle project |
| `android/.../AdBlockClient.kt` | Android ad blocking |
| `.github/workflows/build.yml` | Builds and tests macOS, Windows, Linux and Android on every push; publishes the release for the `Cargo.toml` version on pushes to `main` |
