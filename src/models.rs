//! Speech model packs: what each engine needs, where it lives, and an in-app downloader.
//! Files are pinned by URL (fixed Hugging Face commits) and SHA-256, the same list as
//! scripts/download-models.{sh,ps1}. Downloads resume from `.part` files and are checked
//! before they replace anything.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};

use crate::config::{resolve, EngineConfig, EngineKind};

const NEMO: &str = "https://huggingface.co/Garnet-Owl/nemo-voice-typing-asr/resolve/c5d3f9b11ddaf05ccd4b93e376a4f3fe1d414a39";
const PARAKEET: &str = "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/41d4fb3bd557d47b9d48e0af8160f2fe7d3c05b9";
const MOON_URL: &str = "https://blob.handy.computer/moonshine-medium-streaming-en.tar.gz";
const MOON_TAR_SHA: &str = "07a66f3bff1c77e75a2f637e5a263928a08baae3c29c4c053fc968a9a9373d13";
const VAD_SHA: &str = "a4a068cd6cf1ea8355b84327595838ca748ec29a25bc91fc82e6c299ccdc5808";
const VAD_SIZE: u64 = 2_243_022;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PackId {
    Nemotron,
    Moonshine,
    Parakeet,
}

impl PackId {
    pub const ALL: [PackId; 3] = [PackId::Nemotron, PackId::Moonshine, PackId::Parakeet];
    pub fn for_engine(k: EngineKind) -> PackId {
        match k {
            EngineKind::Nemotron => PackId::Nemotron,
            EngineKind::Moonshine => PackId::Moonshine,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            PackId::Nemotron => "Nemotron (main engine)",
            PackId::Moonshine => "Moonshine (fallback engine)",
            PackId::Parakeet => "Parakeet (second pass)",
        }
    }
    /// Approximate download size, for the buttons.
    pub fn size_mb(self) -> u32 {
        match self {
            PackId::Nemotron => 730,
            PackId::Moonshine => 290,
            PackId::Parakeet => 650,
        }
    }
}

/// One file to fetch: url, destination, SHA-256, expected size (0 = unknown).
struct Item {
    url: String,
    dest: PathBuf,
    sha: &'static str,
    size: u64,
}

fn nemotron_items(cfg: &EngineConfig) -> Vec<Item> {
    let d = resolve(&cfg.nemotron_dir);
    let f = |name: &str, sha: &'static str, size: u64| Item { url: format!("{NEMO}/{name}"), dest: d.join(name), sha, size };
    vec![
        f("encoder.onnx", "89b7a08b5b1837bc1c8b3019ae0bc361cdce7250453b2daca6591473c8dd52b4", 2_738_954),
        f("encoder.onnx.data", "1a7060f5bf919f3f76a48a0269b5134e2ce194e625206f238c4d4ed453093d0b", 687_187_753),
        f("decoder.onnx", "3bbf05aa83ef9942a24d15fb7bc395b55fa369b2aea2883ca71f457b77df7a9b", 4_414),
        f("decoder.onnx.data", "cdeaea6b84d05747168ebc6fae03a58a7b66ebd65e3959f70c8df5bfd18276c0", 28_879_360),
        f("joint.onnx", "4d78d3a0affc978c698e4bb04440e80f35f878e7ed957390c8c148315e31072d", 1_917),
        f("joint.onnx.data", "a9c4504f7cce1935de59de7a8dfff87e7a710c37871286de6a978ff424f1f88f", 6_893_060),
        f("vocab.txt", "fbbb3ac65aebb9f0be6020f46f3e4d0ef326b85d852d7ab92db263798b27be34", 4_939),
        f("genai_config.json", "05a7eb7cb0d9e1c0858c0624bf248beb3d1dfa1cef6d9a6effc01b479724423c", 2_108),
        f("LICENSE", "a6f5b307e3ff1acc20fa2fca4ff20fa19c2e2e605fa1f2993e434683803eb61f", 1_082),
    ]
}

fn vad_item(cfg: &EngineConfig) -> Item {
    Item { url: format!("{NEMO}/silero_vad.onnx"), dest: resolve(&cfg.vad_model), sha: VAD_SHA, size: VAD_SIZE }
}

/// Moonshine ships as one archive; these are the files it must leave behind.
const MOON_FILES: [(&str, &str); 7] = [
    ("frontend.ort", "378fe8a5d7090a1b9ab88bbb1fc95bde010cdd64ec23419350d2d23c675636e9"),
    ("encoder.ort", "a5f11167a62eef61787fe8410453257d6ddb8eba90af461a9604e5f2e93d5322"),
    ("adapter.ort", "16307442b7f4229f2f1511fc51b545cec9616e55872c588f3a297bbc6f4762ea"),
    ("cross_kv.ort", "354b9a955caeb768b528f447f0a36ce4b850ca7b4531900165df304d97904fba"),
    ("decoder_kv.ort", "fa67aa87521247f5bf44d3e44d4e4978e58c1f114249c3c6909c882624056715"),
    ("streaming_config.json", "28e83b7a28e91472692a035e0dae3116422ae43aeb2bef5ed822c44ce89b88af"),
    ("tokenizer.bin", "6884b35fd6377d4c4d32336a0bc152f36b64d1e45b6503683cdc238250a8472d"),
];

fn parakeet_items(cfg: &EngineConfig) -> Vec<Item> {
    let d = resolve(&cfg.parakeet_dir);
    let f = |name: &str, sha: &'static str, size: u64| Item { url: format!("{PARAKEET}/{name}"), dest: d.join(name), sha, size };
    vec![
        f("config.json", "eaab520009b972fb278a2ecdadb80661031aac7d14cda8b23b6a89eefe1ddd1c", 221),
        f("vocab.txt", "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d", 9_384),
        f("nemo128.onnx", "52a876971ab68a567d3654ae5790234601146ca2808381204e00fdc5b99a3c07", 138_778),
        f("decoder_joint-model.int8.onnx", "17de74bc12c87e81556d22d811a836cdab8ff271ea4aedb66c8122422e692804", 16_218_774),
        f("encoder-model.int8.onnx", "cae99be49f7c3534ca5325aa268a824cea7892041683d52e2827d6797b1da93f", 636_386_400),
    ]
}

/// Files that must exist for a pack to be usable.
fn required_files(id: PackId, cfg: &EngineConfig) -> Vec<(PathBuf, &'static str)> {
    match id {
        PackId::Nemotron => nemotron_items(cfg).into_iter().chain([vad_item(cfg)]).map(|i| (i.dest, i.sha)).collect(),
        PackId::Moonshine => {
            let d = resolve(&cfg.moonshine_dir);
            MOON_FILES.iter().map(|(n, s)| (d.join(n), *s)).chain([(resolve(&cfg.vad_model), VAD_SHA)]).collect()
        }
        PackId::Parakeet => parakeet_items(cfg).into_iter().map(|i| (i.dest, i.sha)).collect(),
    }
}

/// Quick check: every file is there and not empty (hashes are checked on download and on Verify).
pub fn installed(id: PackId, cfg: &EngineConfig) -> bool {
    required_files(id, cfg).iter().all(|(p, _)| fs::metadata(p).map(|m| m.is_file() && m.len() > 0).unwrap_or(false))
}

#[derive(Clone, Default)]
pub struct Progress {
    /// Pack being downloaded or verified.
    pub active: Option<PackId>,
    pub verifying: bool,
    pub file: String,
    pub done: u64,
    pub total: u64,
    /// Last result per pack: Ok(message) or Err(message).
    pub results: Vec<(PackId, Result<String, String>)>,
    /// Bumped whenever a pack finishes, so the app can reload the engine.
    pub generation: u64,
}

impl Progress {
    pub fn result(&self, id: PackId) -> Option<&Result<String, String>> {
        self.results.iter().rev().find(|(p, _)| *p == id).map(|(_, r)| r)
    }
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

#[derive(Clone)]
pub struct Downloader {
    pub progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
    queue: Arc<Mutex<Vec<(PackId, bool)>>>,
}

impl Downloader {
    pub fn new() -> Self {
        Self { progress: Arc::default(), cancel: Arc::default(), queue: Arc::default() }
    }

    pub fn busy(&self) -> bool {
        self.progress.lock().active.is_some() || !self.queue.lock().is_empty()
    }

    pub fn queued(&self, id: PackId) -> bool {
        self.queue.lock().iter().any(|(p, _)| *p == id)
    }

    /// Download (or with `verify_only`, hash-check) packs in order, one at a time, on a worker thread.
    pub fn start(&self, packs: &[PackId], verify_only: bool, cfg: &EngineConfig, repaint: impl Fn() + Send + 'static) {
        let was_idle = !self.busy();
        {
            let mut q = self.queue.lock();
            for p in packs {
                if !q.iter().any(|(x, _)| x == p) && self.progress.lock().active != Some(*p) {
                    q.push((*p, verify_only));
                }
            }
        }
        if !was_idle {
            return;
        }
        self.cancel.store(false, Ordering::Relaxed);
        let me = self.clone();
        let cfg = cfg.clone();
        std::thread::Builder::new()
            .name("models".into())
            .spawn(move || loop {
                let next = {
                    let mut q = me.queue.lock();
                    if q.is_empty() {
                        None
                    } else {
                        Some(q.remove(0))
                    }
                };
                let Some((id, verify)) = next else {
                    me.progress.lock().active = None;
                    repaint();
                    break;
                };
                {
                    let mut p = me.progress.lock();
                    p.active = Some(id);
                    p.verifying = verify;
                    p.done = 0;
                    p.total = 0;
                    p.file.clear();
                }
                repaint();
                let r = if verify { me.verify(id, &cfg) } else { me.fetch(id, &cfg, &repaint) };
                match &r {
                    Ok(m) => tracing::info!("models: {}: {m}", id.name()),
                    Err(e) => tracing::warn!("models: {}: {e:#}", id.name()),
                }
                let mut p = me.progress.lock();
                p.results.push((id, r.map_err(|e| format!("{e:#}"))));
                p.generation += 1;
                drop(p);
                if me.cancel.load(Ordering::Relaxed) {
                    me.queue.lock().clear();
                }
                repaint();
            })
            .expect("spawn model downloader");
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.queue.lock().clear();
    }

    fn set_file(&self, name: &str) {
        self.progress.lock().file = name.to_string();
    }

    fn verify(&self, id: PackId, cfg: &EngineConfig) -> Result<String> {
        let files = required_files(id, cfg);
        let total: u64 = files.iter().map(|(p, _)| fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum();
        self.progress.lock().total = total;
        let mut bad = Vec::new();
        for (path, sha) in &files {
            self.set_file(&file_name(path));
            if !path.exists() || !sha_matches(path, sha, Some(&self.progress), &self.cancel)? {
                bad.push(file_name(path));
            }
            if self.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
        }
        if bad.is_empty() {
            Ok(format!("all {} files verified", files.len()))
        } else {
            bail!("missing or damaged: {}", bad.join(", "))
        }
    }

    fn fetch(&self, id: PackId, cfg: &EngineConfig, repaint: &dyn Fn()) -> Result<String> {
        let agent = agent();
        match id {
            PackId::Nemotron | PackId::Parakeet => {
                let mut items = if id == PackId::Nemotron { nemotron_items(cfg) } else { parakeet_items(cfg) };
                if id == PackId::Nemotron {
                    items.push(vad_item(cfg));
                }
                self.progress.lock().total = items.iter().map(|i| i.size).sum();
                for it in &items {
                    self.ensure(&agent, it, repaint)?;
                }
                Ok(format!("{} files downloaded and verified", items.len()))
            }
            PackId::Moonshine => {
                let dir = resolve(&cfg.moonshine_dir);
                let all_ok = MOON_FILES.iter().all(|(n, s)| sha_matches(&dir.join(n), s, None, &self.cancel).unwrap_or(false));
                let vad = vad_item(cfg);
                if !all_ok {
                    // the archive holds a folder named like the default; extract beside it, then
                    // move into the configured folder if that differs
                    let parent = dir.parent().map(Path::to_path_buf).unwrap_or_else(|| resolve("models"));
                    let tar = parent.join("moonshine-medium-streaming-en.tar.gz");
                    self.ensure(&agent, &Item { url: MOON_URL.into(), dest: tar.clone(), sha: MOON_TAR_SHA, size: 0 }, repaint)?;
                    self.set_file("unpacking");
                    repaint();
                    let staging = parent.join(".moonshine-unpack");
                    let _ = fs::remove_dir_all(&staging);
                    fs::create_dir_all(&staging)?;
                    let gz = flate2::read::GzDecoder::new(fs::File::open(&tar)?);
                    tar::Archive::new(gz).unpack(&staging).context("unpacking Moonshine")?;
                    let src = find_dir_with(&staging, "encoder.ort").ok_or_else(|| anyhow!("archive has no encoder.ort"))?;
                    fs::create_dir_all(&dir)?;
                    for (n, _) in MOON_FILES {
                        fs::rename(src.join(n), dir.join(n)).with_context(|| format!("placing {n}"))?;
                    }
                    let _ = fs::remove_dir_all(&staging);
                    let _ = fs::remove_file(&tar);
                    for (n, s) in MOON_FILES {
                        if !sha_matches(&dir.join(n), s, None, &self.cancel)? {
                            bail!("{n} is damaged after unpacking");
                        }
                    }
                }
                self.ensure(&agent, &vad, repaint)?;
                Ok("downloaded and verified".into())
            }
        }
    }

    /// Make sure one file is present and matches its hash, downloading (with resume) if not.
    fn ensure(&self, agent: &ureq::Agent, it: &Item, repaint: &dyn Fn()) -> Result<()> {
        let name = file_name(&it.dest);
        self.set_file(&name);
        if it.dest.exists() && (it.size == 0 || fs::metadata(&it.dest)?.len() == it.size) && sha_matches(&it.dest, it.sha, None, &self.cancel)? {
            self.progress.lock().done += it.size;
            return Ok(());
        }
        if let Some(d) = it.dest.parent() {
            fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
        }
        let part = PathBuf::from(format!("{}.part", it.dest.display()));
        let base_done = self.progress.lock().done;
        let mut last_err = None;
        for attempt in 1..=4 {
            match self.download(agent, it, &part, base_done, repaint) {
                Ok(()) => {
                    self.set_file(&format!("{name} (checking)"));
                    if sha_matches(&part, it.sha, None, &self.cancel)? {
                        fs::rename(&part, &it.dest).with_context(|| format!("placing {name}"))?;
                        let mut p = self.progress.lock();
                        p.done = base_done + it.size.max(fs::metadata(&it.dest).map(|m| m.len()).unwrap_or(0));
                        return Ok(());
                    }
                    let _ = fs::remove_file(&part);
                    last_err = Some(anyhow!("{name}: checksum mismatch"));
                }
                Err(e) => {
                    if self.cancel.load(Ordering::Relaxed) {
                        bail!("cancelled");
                    }
                    tracing::warn!("models: {name}: attempt {attempt}: {e:#}");
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow!("{name}: failed")))
    }

    fn download(&self, agent: &ureq::Agent, it: &Item, part: &Path, base_done: u64, repaint: &dyn Fn()) -> Result<()> {
        let have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
        if it.size > 0 && have == it.size {
            return Ok(());
        }
        let mut req = agent.get(&it.url);
        if have > 0 {
            req = req.header("Range", &format!("bytes={have}-"));
        }
        let resp = req.call().with_context(|| format!("requesting {}", it.url))?;
        let resumed = resp.status().as_u16() == 206;
        let len = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let start = if resumed { have } else { 0 };
        if it.size == 0 && len > 0 {
            self.progress.lock().total = base_done + start + len;
        }
        let mut file = fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(part)?;
        let mut reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
        let mut buf = vec![0u8; 256 * 1024];
        let mut got = start;
        let mut last = std::time::Instant::now();
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let n = reader.read(&mut buf).context("reading download")?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).context("writing to disk (is it full?)")?;
            got += n as u64;
            if last.elapsed().as_millis() > 100 {
                self.progress.lock().done = base_done + got;
                repaint();
                last = std::time::Instant::now();
            }
        }
        file.flush()?;
        self.progress.lock().done = base_done + got;
        if len > 0 && got != start + len {
            bail!("connection closed early ({got} of {} bytes)", start + len);
        }
        Ok(())
    }
}

// ring rather than aws-lc: no cmake/NASM needed to build on Windows
#[allow(deprecated)]
pub(crate) fn agent() -> ureq::Agent {
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(60)))
        .user_agent(concat!("Subordinate/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn find_dir_with(root: &Path, file: &str) -> Option<PathBuf> {
    if root.join(file).is_file() {
        return Some(root.to_path_buf());
    }
    for e in fs::read_dir(root).ok()?.flatten() {
        if e.path().is_dir() {
            if let Some(d) = find_dir_with(&e.path(), file) {
                return Some(d);
            }
        }
    }
    None
}

/// SHA-256 of a file against `want`; optionally adds bytes read to the progress counter.
pub(crate) fn sha_matches(path: &Path, want: &str, progress: Option<&Arc<Mutex<Progress>>>, cancel: &AtomicBool) -> Result<bool> {
    let Ok(mut f) = fs::File::open(path) else { return Ok(false) };
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        if let Some(p) = progress {
            p.lock().done += n as u64;
        }
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(got == want)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Network test: `SUB_MODEL_TEST=/some/dir cargo test --release models -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn download_resume_and_unpack() {
        let root = PathBuf::from(std::env::var("SUB_MODEL_TEST").expect("SUB_MODEL_TEST"));
        let mut cfg = EngineConfig::default();
        cfg.vad_model = root.join("silero_vad.onnx").display().to_string();
        cfg.moonshine_dir = root.join("moonshine-medium-streaming-en").display().to_string();
        let d = Downloader::new();
        let agent = agent();
        // resume: start from half a .part file
        let vad = vad_item(&cfg);
        let _ = fs::remove_file(&vad.dest);
        let full = {
            let mut b = Vec::new();
            agent.get(&vad.url).call().unwrap().into_body().into_with_config().limit(u64::MAX).reader().read_to_end(&mut b).unwrap();
            b
        };
        fs::create_dir_all(&root).unwrap();
        fs::write(format!("{}.part", vad.dest.display()), &full[..full.len() / 2]).unwrap();
        d.ensure(&agent, &vad, &|| {}).unwrap();
        assert!(sha_matches(&vad.dest, VAD_SHA, None, &AtomicBool::new(false)).unwrap());
        // archive pack end to end
        let r = d.fetch(PackId::Moonshine, &cfg, &|| {}).unwrap();
        println!("moonshine: {r}");
        assert!(installed(PackId::Moonshine, &cfg));
        assert!(d.verify(PackId::Moonshine, &cfg).is_ok());
    }
}
