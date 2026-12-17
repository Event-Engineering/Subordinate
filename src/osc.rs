//! OSC remote control over UDP: the Subordinate Companion module, or any OSC sender
//! (Companion's Generic OSC module, QLab, TouchOSC).
//!
//! Commands (the `/subordinate` prefix is optional). A state address with no argument toggles;
//! with an int/float/bool/string argument, non-zero or "on"/"true" sets it on.
//!   /subordinate/captioning [0|1]   start/stop recognition   (/start, /stop)
//!   /subordinate/captions   [0|1]   fade captions in/out     (/show, /hide)
//!   /subordinate/freeze     [0|1]
//!   /subordinate/blank      [0|1]   alias: 1 hides captions, 0 shows them
//!   /subordinate/testpattern [0|1]
//!   /subordinate/clear
//!   /subordinate/status             reply once with the full state
//!   /subordinate/subscribe [port] [name]
//!                                   send state to the sender (or to `port` on the sender's address)
//!                                   on every change, for 60 s; renew within that time to stay subscribed
//!   /subordinate/unsubscribe [port]
//!
//! State goes out as `/subordinate/state/<name>` with one argument:
//!   captioning, captions, freeze, testpattern, noaudio, behind   int 0|1
//!   latency                                                      int ms (0 = none yet)
//!   engine, status, line, uptime, version                        string
//! to subscribers and to the optional fixed feedback address: changes within a quarter second,
//! uptime every second, and the full state every 5 s (UDP can drop a packet).
//!
//! The listener is advertised over Bonjour/mDNS as `_subordinate._udp`, so Companion can list it.

use crate::app::OnAir;
use crate::audio::AudioShared;
use crate::config::OscConfig;
use crate::pipeline::{Cmd, Stats};
use crossbeam_channel::Sender;
use parking_lot::Mutex;
use rosc::{OscMessage, OscPacket, OscType};
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SUB_TTL: Duration = Duration::from_secs(60);
const MDNS_TYPE: &str = "_subordinate._udp.local.";

#[derive(Default)]
pub struct OscShared {
    pub cfg: Mutex<OscConfig>,
    pub status: Mutex<String>,
    /// Last message received, for the UI.
    pub last: Mutex<Option<(Instant, String)>>,
    /// Subscribed controllers (e.g. Companion), for the UI.
    pub clients: Mutex<Vec<Client>>,
}

#[derive(Clone, Debug)]
pub struct Client {
    pub addr: SocketAddr,
    pub name: String,
    pub until: Instant,
}

/// Where the state comes from. All shared with the UI; nothing here depends on the window being drawn.
pub struct Sources {
    pub on_air: Arc<Mutex<OnAir>>,
    pub cmd_tx: Sender<Cmd>,
    pub audio: Arc<AudioShared>,
    pub stats: Arc<Mutex<Stats>>,
    pub no_audio_secs: f32,
    pub repaint: Arc<dyn Fn() + Send + Sync>,
    pub stop: Arc<AtomicBool>,
}

pub fn spawn(cfg: OscConfig, src: Sources) -> Arc<OscShared> {
    let sh = Arc::new(OscShared { cfg: Mutex::new(cfg), ..Default::default() });
    let me = sh.clone();
    std::thread::Builder::new().name("osc".into()).spawn(move || run(me, src)).ok();
    sh
}

#[derive(Clone, Default, PartialEq, Debug)]
struct Snapshot {
    captioning: bool,
    captions: bool,
    freeze: bool,
    testpattern: bool,
    noaudio: bool,
    behind: bool,
    latency: i32,
    engine: String,
    status: String,
    line: String,
}

impl Snapshot {
    fn take(src: &Sources) -> Self {
        let (captioning, captions, freeze, testpattern, line) = {
            let a = src.on_air.lock();
            (a.running, a.show, a.frozen, a.test_pattern, a.transcript.back().cloned().unwrap_or_default())
        };
        let st = src.stats.lock();
        Snapshot {
            captioning,
            captions,
            freeze,
            testpattern,
            noaudio: captioning && src.audio.secs_without_signal() > src.no_audio_secs,
            behind: captioning && st.rtf > 0.8,
            latency: if captioning { st.last_latency_ms.round() as i32 } else { 0 },
            engine: st.engine_name.clone(),
            status: st.engine_status.clone(),
            line,
        }
    }

    /// Messages for every field that differs from `prev` (all of them with no `prev`).
    fn messages(&self, prev: Option<&Snapshot>) -> Vec<OscMessage> {
        let mut out = Vec::new();
        let mut int = |n: &str, v: i32, p: Option<i32>| {
            if p != Some(v) {
                out.push(state_msg(n, OscType::Int(v)));
            }
        };
        int("captioning", self.captioning as i32, prev.map(|p| p.captioning as i32));
        int("captions", self.captions as i32, prev.map(|p| p.captions as i32));
        int("freeze", self.freeze as i32, prev.map(|p| p.freeze as i32));
        int("testpattern", self.testpattern as i32, prev.map(|p| p.testpattern as i32));
        int("noaudio", self.noaudio as i32, prev.map(|p| p.noaudio as i32));
        int("behind", self.behind as i32, prev.map(|p| p.behind as i32));
        int("latency", self.latency, prev.map(|p| p.latency));
        for (n, v, p) in [
            ("engine", &self.engine, prev.map(|p| &p.engine)),
            ("status", &self.status, prev.map(|p| &p.status)),
            ("line", &self.line, prev.map(|p| &p.line)),
        ] {
            if p != Some(v) {
                out.push(state_msg(n, OscType::String(v.clone())));
            }
        }
        out
    }
}

fn state_msg(name: &str, arg: OscType) -> OscMessage {
    OscMessage { addr: format!("/subordinate/state/{name}"), args: vec![arg] }
}

fn uptime_msg(started: Instant) -> OscMessage {
    let s = started.elapsed().as_secs();
    state_msg("uptime", OscType::String(format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)))
}

fn version_msg() -> OscMessage {
    state_msg("version", OscType::String(env!("CARGO_PKG_VERSION").into()))
}

fn run(sh: Arc<OscShared>, src: Sources) {
    let started = Instant::now();
    let mut bound: Option<(OscConfig, UdpSocket)> = None;
    let mut mdns: Option<Mdns> = None;
    let mut buf = [0u8; rosc::decoder::MTU];
    let mut sent: Option<Snapshot> = None;
    let (mut last_diff, mut last_tick, mut last_full) = (Instant::now(), Instant::now(), Instant::now());
    while !src.stop.load(Ordering::Relaxed) {
        let cfg = sh.cfg.lock().clone();
        if bound.as_ref().map(|(c, _)| c.enabled != cfg.enabled || c.port != cfg.port).unwrap_or(true) {
            bound = None;
            mdns = None;
            sh.clients.lock().clear();
            if !cfg.enabled {
                *sh.status.lock() = "Off".into();
                std::thread::sleep(Duration::from_millis(300));
                bound = UdpSocket::bind("127.0.0.1:0").ok().map(|s| (cfg.clone(), s)); // placeholder so we don't spin rebinding
                continue;
            }
            match UdpSocket::bind(("0.0.0.0", cfg.port)) {
                Ok(s) => {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                    *sh.status.lock() = format!("Listening on UDP {}", cfg.port);
                    tracing::info!("OSC listening on UDP {}", cfg.port);
                    mdns = Mdns::advertise(cfg.port);
                    bound = Some((cfg.clone(), s));
                }
                Err(e) => {
                    *sh.status.lock() = format!("Port {} unavailable: {e}", cfg.port);
                    tracing::warn!("OSC bind {} failed: {e}", cfg.port);
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            }
        }
        let Some((bcfg, sock)) = bound.as_mut() else { continue };
        bcfg.feedback = cfg.feedback.clone();
        if !cfg.enabled {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let _keep = &mdns;
        let mut targets: Vec<SocketAddr> = feedback_addr(&cfg.feedback).into_iter().collect();
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                if let Ok((_, pkt)) = rosc::decoder::decode_udp(&buf[..n]) {
                    let mut msgs = Vec::new();
                    flatten(pkt, &mut msgs);
                    let mut changed = false;
                    for m in msgs {
                        *sh.last.lock() = Some((Instant::now(), format!("{} {}", m.addr, fmt_args(&m.args))));
                        match handle(&m, &src.on_air, &src.cmd_tx) {
                            Handled::Changed => changed = true,
                            Handled::Status => send(sock, &[from], &full(&src, started)),
                            Handled::Subscribe => {
                                let to = reply_addr(from, &m.args);
                                let name = m.args.iter().find_map(|a| if let OscType::String(s) = a { Some(s.clone()) } else { None }).unwrap_or_else(|| "OSC client".into());
                                let mut cl = sh.clients.lock();
                                let fresh = !cl.iter().any(|c| c.addr == to);
                                cl.retain(|c| c.addr != to);
                                cl.push(Client { addr: to, name: name.clone(), until: Instant::now() + SUB_TTL });
                                drop(cl);
                                if fresh {
                                    tracing::info!("OSC: {name} at {to} subscribed");
                                    repaint_soon(&src);
                                }
                                send(sock, &[to], &full(&src, started));
                                if sent.is_none() {
                                    // first listener: it now has everything, so only changes from here on
                                    sent = Some(Snapshot::take(&src));
                                    last_full = Instant::now();
                                }
                            }
                            Handled::Unsubscribe => {
                                let to = reply_addr(from, &m.args);
                                sh.clients.lock().retain(|c| c.addr != to);
                                tracing::info!("OSC: {to} unsubscribed");
                                repaint_soon(&src);
                            }
                            Handled::Unknown => tracing::debug!("OSC: unknown address {}", m.addr),
                        }
                    }
                    if changed {
                        (src.repaint)();
                        last_diff = Instant::now() - Duration::from_secs(1); // push the change straight out
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => {}
        }
        {
            let mut cl = sh.clients.lock();
            let before = cl.len();
            cl.retain(|c| c.until > Instant::now());
            if cl.len() != before {
                repaint_soon(&src);
            }
            targets.extend(cl.iter().map(|c| c.addr));
        }
        if targets.is_empty() {
            sent = None;
            continue;
        }
        if last_full.elapsed() >= Duration::from_secs(5) {
            last_full = Instant::now();
            last_diff = last_full;
            sent = Some(Snapshot::take(&src));
            send(sock, &targets, &full(&src, started));
        } else if last_diff.elapsed() >= Duration::from_millis(250) {
            last_diff = Instant::now();
            let now = Snapshot::take(&src);
            let msgs = now.messages(sent.as_ref());
            if !msgs.is_empty() {
                send(sock, &targets, &msgs);
            }
            sent = Some(now);
        }
        if last_tick.elapsed() >= Duration::from_secs(1) {
            last_tick = Instant::now();
            send(sock, &targets, &[uptime_msg(started)]);
        }
    }
}

fn repaint_soon(src: &Sources) {
    (src.repaint)();
}

fn full(src: &Sources, started: Instant) -> Vec<OscMessage> {
    let mut v = Snapshot::take(src).messages(None);
    v.push(uptime_msg(started));
    v.push(version_msg());
    v
}

/// The sender's address, or its IP with the port given as the first int argument.
fn reply_addr(from: SocketAddr, args: &[OscType]) -> SocketAddr {
    let port = args.iter().find_map(|a| match a {
        OscType::Int(p) if (1..=65535).contains(p) => Some(*p as u16),
        _ => None,
    });
    SocketAddr::new(from.ip(), port.unwrap_or(from.port()))
}

fn send(sock: &UdpSocket, to: &[SocketAddr], msgs: &[OscMessage]) {
    for m in msgs {
        if let Ok(b) = rosc::encoder::encode(&OscPacket::Message(m.clone())) {
            for a in to {
                let _ = sock.send_to(&b, a);
            }
        }
    }
}

/// Bonjour advertisement of the OSC port; withdrawn when dropped.
struct Mdns {
    daemon: mdns_sd::ServiceDaemon,
    fullname: String,
}

impl Mdns {
    fn advertise(port: u16) -> Option<Self> {
        let host = sysinfo::System::host_name().ok().map(String::from).unwrap_or_else(|| "subordinate".into());
        let short = host.trim_end_matches(".local").split('.').next().unwrap_or("subordinate").to_string();
        let label: String = short.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
        let daemon = mdns_sd::ServiceDaemon::new().map_err(|e| tracing::warn!("mDNS unavailable: {e}")).ok()?;
        let props = [("version", env!("CARGO_PKG_VERSION"))];
        let info = mdns_sd::ServiceInfo::new(MDNS_TYPE, &format!("Subordinate on {short}"), &format!("{label}.local."), "", port, &props[..])
            .map_err(|e| tracing::warn!("mDNS service info: {e}"))
            .ok()?
            .enable_addr_auto();
        let fullname = info.get_fullname().to_string();
        match daemon.register(info) {
            Ok(()) => {
                tracing::info!("advertising {fullname} on port {port}");
                Some(Self { daemon, fullname })
            }
            Err(e) => {
                tracing::warn!("mDNS register failed: {e}");
                None
            }
        }
    }
}

impl Drop for Mdns {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn feedback_addr(s: &str) -> Option<SocketAddr> {
    if s.trim().is_empty() {
        return None;
    }
    s.trim().to_socket_addrs().ok()?.next()
}

fn flatten(p: OscPacket, out: &mut Vec<OscMessage>) {
    match p {
        OscPacket::Message(m) => out.push(m),
        OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| flatten(p, out)),
    }
}

fn fmt_args(a: &[OscType]) -> String {
    a.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(" ")
}

/// First argument as on/off; None means toggle.
fn arg_bool(args: &[OscType]) -> Option<bool> {
    Some(match args.first()? {
        OscType::Int(i) => *i != 0,
        OscType::Long(i) => *i != 0,
        OscType::Float(f) => *f > 0.5,
        OscType::Double(f) => *f > 0.5,
        OscType::Bool(b) => *b,
        OscType::String(s) => matches!(s.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes" | "show" | "start"),
        _ => return None,
    })
}

enum Handled {
    Changed,
    Status,
    Subscribe,
    Unsubscribe,
    Unknown,
}

fn handle(m: &OscMessage, on_air: &Mutex<OnAir>, cmd_tx: &Sender<Cmd>) -> Handled {
    let addr = m.addr.trim_end_matches('/').to_ascii_lowercase();
    let addr = addr.strip_prefix("/subordinate").unwrap_or(&addr);
    match addr {
        "/status" | "/state" => return Handled::Status,
        "/subscribe" => return Handled::Subscribe,
        "/unsubscribe" => return Handled::Unsubscribe,
        _ => {}
    }
    let arg = arg_bool(&m.args);
    let mut sh = on_air.lock();
    let set = |cur: bool, a: Option<bool>| a.unwrap_or(!cur);
    match addr {
        "/captioning" | "/running" | "/start" | "/stop" => {
            let v = match addr {
                "/start" => true,
                "/stop" => false,
                _ => set(sh.running, arg),
            };
            if v != sh.running {
                sh.running = v;
                sh.model.clear();
                let _ = cmd_tx.send(Cmd::SetRunning(v));
            }
        }
        "/captions" | "/show" | "/hide" => {
            sh.show = match addr {
                "/show" => true,
                "/hide" => false,
                _ => set(sh.show, arg),
            }
        }
        "/freeze" => {
            sh.frozen = set(sh.frozen, arg);
            if !sh.frozen {
                sh.model.clear();
            }
        }
        "/blank" => sh.show = !set(!sh.show, arg),
        "/testpattern" | "/test" => sh.test_pattern = set(sh.test_pattern, arg),
        "/clear" => sh.model.clear(),
        _ => return Handled::Unknown,
    }
    Handled::Changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_parse_as_on_off() {
        assert_eq!(arg_bool(&[]), None);
        assert_eq!(arg_bool(&[OscType::Int(0)]), Some(false));
        assert_eq!(arg_bool(&[OscType::Float(1.0)]), Some(true));
        assert_eq!(arg_bool(&[OscType::String("on".into())]), Some(true));
    }

    #[test]
    fn subscribe_reply_address() {
        let from: SocketAddr = "192.168.1.20:51000".parse().unwrap();
        assert_eq!(reply_addr(from, &[]), from);
        assert_eq!(reply_addr(from, &[OscType::Int(9100), OscType::String("Companion".into())]), "192.168.1.20:9100".parse().unwrap());
    }

    #[test]
    fn snapshot_diffs_only_changes() {
        let a = Snapshot { captioning: true, latency: 600, line: "hello".into(), ..Default::default() };
        assert_eq!(a.messages(None).len(), 10);
        let mut b = a.clone();
        b.latency = 650;
        let d = b.messages(Some(&a));
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].addr, "/subordinate/state/latency");
        assert!(b.messages(Some(&b)).is_empty());
    }
}
