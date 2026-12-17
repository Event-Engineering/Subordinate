//! Updates: look for a newer release, and on request download it, check it and install it.
//!
//! Nothing happens on its own beyond the check: the app shows a notice, the operator chooses to
//! install, and installing is refused while captioning. CI publishes `latest.json` with each release:
//!
//! ```json
//! { "version": "0.2.0", "notes": "…", "date": "2027-01-10",
//!   "assets": { "macos-arm64":       { "url": "…dmg", "sha256": "…", "size": 14146920 },
//!               "windows-x64-setup": { "url": "…exe", "sha256": "…", "size": 0 },
//!               "windows-x64-exe":   { "url": "…exe", "sha256": "…", "size": 0 } } }
//! ```
//!
//! Installing:
//! - macOS: mount the disk image, copy the app beside the running one, swap the two, relaunch.
//! - Windows, installed: run the setup in silent mode; it closes this copy and starts the new one.
//! - Windows, portable: swap the exe in place (a running exe can be renamed), relaunch.
//!
//! The previous copy is removed on the next start.

use crate::config::{data_dir, is_portable};
use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

pub const DEFAULT_FEED: &str = "https://github.com/Event-Engineering/Subordinate/releases/latest/download/latest.json";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Feed {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub assets: HashMap<String, Asset>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Asset {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Default)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// A newer release, and whether there is a build for this computer.
    Available(Feed, bool),
    Downloading(Feed, u64, u64),
    Ready(Feed, PathBuf),
    Installing,
    Failed(String),
}

#[derive(Default)]
pub struct State {
    pub phase: Phase,
    /// Last completed check (successful or not), for "checked 5 min ago".
    pub checked: Option<Instant>,
}

#[derive(Clone)]
pub struct Updater {
    pub state: Arc<Mutex<State>>,
    busy: Arc<AtomicBool>,
}

/// Which asset this build installs from.
pub fn asset_key() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("macos-arm64")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some(if is_portable() { "windows-x64-exe" } else { "windows-x64-setup" })
    } else {
        None
    }
}

/// Is `candidate` a later version than `current`? Numeric parts compare as numbers; a version
/// with a pre-release suffix ("0.2.0-beta.1") counts as earlier than the plain one.
pub fn newer(candidate: &str, current: &str) -> bool {
    fn parse(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match v.split_once(['-', '+']) {
            Some((c, _)) => (c, true),
            None => (v, false),
        };
        (core.split('.').map(|p| p.parse().unwrap_or(0)).collect(), pre)
    }
    let (mut a, apre) = parse(candidate);
    let (mut b, bpre) = parse(current);
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    match a.cmp(&b) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => bpre && !apre,
    }
}

impl Updater {
    pub fn new() -> Self {
        Self { state: Arc::default(), busy: Arc::default() }
    }

    pub fn busy(&self) -> bool {
        self.busy.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn run(&self, name: &str, job: impl FnOnce(&Updater) + Send + 'static) {
        if self.busy.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let me = self.clone();
        let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
            job(&me);
            me.busy.store(false, std::sync::atomic::Ordering::Relaxed);
        });
        if spawned.is_err() {
            self.busy.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Fetch the feed. `quiet` keeps a failure out of the UI (background checks on a show network
    /// with no internet shouldn't show an error).
    pub fn check(&self, url: &str, quiet: bool, repaint: impl Fn() + Send + 'static) {
        // a download in hand stays offered; don't knock it back to "available"
        if matches!(self.state.lock().phase, Phase::Ready(..) | Phase::Downloading(..) | Phase::Installing) {
            return;
        }
        let url = url.to_string();
        self.run("update-check", move |me| {
            let before = std::mem::replace(&mut me.state.lock().phase, Phase::Checking);
            repaint();
            let r = fetch_feed(&url);
            let mut st = me.state.lock();
            st.checked = Some(Instant::now());
            st.phase = match r {
                Ok(f) if newer(&f.version, CURRENT) => {
                    tracing::info!("update: {} available (running {CURRENT})", f.version);
                    let ours = asset_key().is_some_and(|k| f.assets.contains_key(k));
                    Phase::Available(f, ours)
                }
                Ok(_) => Phase::UpToDate,
                Err(e) => {
                    tracing::info!("update check: {e:#}");
                    if quiet {
                        match before {
                            Phase::Checking | Phase::Failed(_) => Phase::Idle,
                            p => p,
                        }
                    } else {
                        Phase::Failed(format!("Couldn't check for updates: {}", short_err(&e)))
                    }
                }
            };
            drop(st);
            repaint();
        });
    }

    /// Download and check the build for this computer.
    pub fn download(&self, repaint: impl Fn() + Send + 'static) {
        let Phase::Available(feed, true) = self.state.lock().phase.clone() else { return };
        self.run("update-download", move |me| {
            let r = me.fetch_asset(&feed, &repaint);
            me.state.lock().phase = match r {
                Ok(p) => {
                    tracing::info!("update: {} downloaded to {}", feed.version, p.display());
                    Phase::Ready(feed, p)
                }
                Err(e) => {
                    tracing::warn!("update download: {e:#}");
                    Phase::Failed(format!("Download failed: {}", short_err(&e)))
                }
            };
            repaint();
        });
    }

    fn fetch_asset(&self, feed: &Feed, repaint: &dyn Fn()) -> Result<PathBuf> {
        let key = asset_key().ok_or_else(|| anyhow!("no build for this computer"))?;
        let a = feed.assets.get(key).ok_or_else(|| anyhow!("no {key} build in this release"))?;
        let dir = data_dir().join("updates");
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        // keep only this version's download
        for e in std::fs::read_dir(&dir)?.flatten() {
            if !e.file_name().to_string_lossy().contains(&feed.version) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let name = a.url.rsplit('/').next().filter(|n| !n.is_empty() && !n.contains(['\\', '?'])).unwrap_or("update.bin");
        let name = if name.contains(&feed.version) { name.to_string() } else { format!("{}-{name}", feed.version) };
        let dest = dir.join(&name);
        let never = AtomicBool::new(false);
        if dest.exists() && crate::models::sha_matches(&dest, &a.sha256, None, &never)? {
            return Ok(dest);
        }
        let part = dir.join(format!("{name}.part"));
        let agent = crate::models::agent();
        let mut resp = agent.get(&a.url).call().with_context(|| format!("requesting {}", a.url))?;
        let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(a.size);
        let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
        let mut out = std::fs::File::create(&part)?;
        let mut buf = vec![0u8; 256 * 1024];
        let (mut got, mut last) = (0u64, Instant::now());
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            got += n as u64;
            if last.elapsed().as_millis() > 150 {
                last = Instant::now();
                self.state.lock().phase = Phase::Downloading(feed.clone(), got, total);
                repaint();
            }
        }
        out.sync_all()?;
        drop(out);
        if !crate::models::sha_matches(&part, &a.sha256, None, &never)? {
            let _ = std::fs::remove_file(&part);
            bail!("the download didn't match its checksum");
        }
        std::fs::rename(&part, &dest)?;
        Ok(dest)
    }

    /// Put the downloaded update in place and start it. On Ok the caller must quit straight away.
    pub fn install(&self) -> Result<()> {
        let Phase::Ready(feed, file) = self.state.lock().phase.clone() else { bail!("nothing to install") };
        self.state.lock().phase = Phase::Installing;
        let r = install_file(&file);
        match &r {
            Ok(()) => tracing::info!("update: installing {}", feed.version),
            Err(e) => {
                tracing::warn!("update install: {e:#}");
                self.state.lock().phase = Phase::Failed(format!("Couldn't install: {}", short_err(e)));
            }
        }
        r
    }
}

/// Command-line update (`subordinate --update`): the same steps as the app, without the UI.
pub fn update_now(url: &str) -> Result<String> {
    let feed = fetch_feed(url)?;
    if !newer(&feed.version, CURRENT) {
        return Ok(format!("Up to date: {CURRENT} (latest {})", feed.version));
    }
    let key = asset_key().ok_or_else(|| anyhow!("no build for this computer"))?;
    if !feed.assets.contains_key(key) {
        bail!("{} has no {key} build", feed.version);
    }
    println!("Downloading {} ({key})…", feed.version);
    let u = Updater::new();
    let file = u.fetch_asset(&feed, &|| {})?;
    println!("Checked {}", file.display());
    u.state.lock().phase = Phase::Ready(feed.clone(), file);
    u.install()?;
    Ok(format!("Installing {}: the new version starts when this exits", feed.version))
}

fn short_err(e: &anyhow::Error) -> String {
    let s = format!("{e:#}");
    if s.contains("404") || s.contains("status code 404") {
        "no release found at the update address".into()
    } else if s.contains("dns") || s.contains("resolve") || s.contains("onnect") {
        "no internet connection".into()
    } else {
        s.chars().take(160).collect()
    }
}

fn fetch_feed(url: &str) -> Result<Feed> {
    let agent = crate::models::agent();
    let mut resp = agent.get(url).call().with_context(|| format!("requesting {url}"))?;
    let body = resp.body_mut().with_config().limit(1 << 20).read_to_string()?;
    let f: Feed = serde_json::from_str(&body).context("reading the release feed")?;
    if f.version.trim().is_empty() {
        bail!("release feed has no version");
    }
    Ok(f)
}

/// Remove what a previous update left behind (the old app copy, the replaced exe).
pub fn cleanup_after_update() {
    // downloads of this version or older have done their job
    if let Ok(rd) = std::fs::read_dir(data_dir().join("updates")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let ver = name.split(['-', '_']).find(|p| p.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()) && p.contains('.'));
            if ver.is_none_or(|v| !newer(v, CURRENT)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    if let Some(app) = running_app_bundle() {
        if let Some(parent) = app.parent() {
            let _ = std::fs::remove_dir_all(parent.join(".Subordinate-old.app"));
            let _ = std::fs::remove_dir_all(parent.join(".Subordinate-update.app"));
        }
    }
    if cfg!(windows) {
        if let Ok(exe) = std::env::current_exe() {
            let old = exe.with_extension("old.exe");
            // the old copy may take a moment to exit
            std::thread::spawn(move || {
                for _ in 0..20 {
                    if !old.exists() || std::fs::remove_file(&old).is_ok() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
            });
        }
    }
}

/// The .app bundle this process runs from, on macOS.
fn running_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension().is_some_and(|e| e == "app")).then(|| app.to_path_buf())
}

#[cfg(target_os = "macos")]
fn install_file(dmg: &Path) -> Result<()> {
    use std::process::Command;
    let app = running_app_bundle().ok_or_else(|| anyhow!("not running from an app bundle"))?;
    let reveal_instead = |why: &str| -> Result<()> {
        let _ = Command::new("open").arg(dmg).spawn();
        bail!("{why}. The disk image is open: drag Subordinate to Applications to finish")
    };
    if app.to_string_lossy().contains("AppTranslocation") {
        return reveal_instead("this copy is running from a read-only location");
    }
    let parent = app.parent().ok_or_else(|| anyhow!("app has no folder"))?.to_path_buf();
    let mount = std::env::temp_dir().join(format!("subordinate-update-{}", std::process::id()));
    std::fs::create_dir_all(&mount)?;
    let ok = Command::new("hdiutil").args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(dmg).status()?.success();
    if !ok {
        bail!("couldn't open the disk image");
    }
    let staged = parent.join(".Subordinate-update.app");
    let _ = std::fs::remove_dir_all(&staged);
    let copied = Command::new("ditto").arg(mount.join("Subordinate.app")).arg(&staged).status();
    let _ = Command::new("hdiutil").args(["detach", "-quiet"]).arg(&mount).status();
    let _ = std::fs::remove_dir(&mount);
    if !copied.map(|s| s.success()).unwrap_or(false) || !staged.join("Contents/MacOS/subordinate").is_file() {
        let _ = std::fs::remove_dir_all(&staged);
        return reveal_instead(&format!("couldn't write to {}", parent.display()));
    }
    let old = parent.join(".Subordinate-old.app");
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(&app, &old).with_context(|| format!("moving {} aside", app.display()))?;
    if let Err(e) = std::fs::rename(&staged, &app) {
        let _ = std::fs::rename(&old, &app);
        return Err(e).context("putting the new version in place");
    }
    // relaunch once this process has gone
    let script = format!("while kill -0 {} 2>/dev/null; do sleep 0.2; done; open \"$0\"", std::process::id());
    Command::new("/bin/sh").arg("-c").arg(script).arg(&app).spawn().context("starting the new version")?;
    Ok(())
}

#[cfg(windows)]
fn install_file(file: &Path) -> Result<()> {
    use std::process::Command;
    if is_portable() {
        let exe = std::env::current_exe()?;
        let old = exe.with_extension("old.exe");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).context("moving the running copy aside")?;
        if let Err(e) = std::fs::copy(file, &exe) {
            let _ = std::fs::rename(&old, &exe);
            return Err(e).context("putting the new version in place");
        }
        Command::new(&exe).spawn().context("starting the new version")?;
    } else {
        // the installer closes this copy (CloseApplications) and starts the new one when silent
        Command::new(file).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"]).spawn().context("starting the installer")?;
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn install_file(_file: &Path) -> Result<()> {
    bail!("updates aren't supported on this system")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(newer("0.2.0", "0.1.0"));
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(newer("1.0", "0.99.1"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(newer("0.2.0", "0.2.0-beta.1"));
        assert!(!newer("0.2.0-beta.1", "0.2.0"));
        assert!(!newer("0.2.0-beta.2", "0.2.0-beta.1")); // pre-releases aren't offered over each other
    }

    #[test]
    fn feed_parses_and_ignores_extra_fields() {
        let f: Feed = serde_json::from_str(r#"{"version":"0.2.0","notes":"Fixes","extra":1,"assets":{"macos-arm64":{"url":"https://x/a.dmg","sha256":"ab","size":3}}}"#).unwrap();
        assert_eq!(f.version, "0.2.0");
        assert_eq!(f.assets["macos-arm64"].size, 3);
    }
}
