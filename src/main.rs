#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod bench;
mod captions;
mod config;
mod engine;
mod models;
mod numbers;
mod update;
mod pipeline;
mod osc;
mod platform;
mod theme;
mod resample;
mod vad;

use config::{Config, EngineKind};

const USAGE: &str = "\
subordinate                         start the caption app
subordinate --bench <file.wav|live> [--engine nemotron|moonshine] [--fast] [--no-second-pass]
                                    [--seconds N] [--device NAME] [--channel N]
subordinate --play <file.wav>       app with a looping WAV instead of live input (rehearsal)
subordinate --list-devices          list audio inputs
subordinate --list-displays         list monitors (index order used by config)
subordinate --update [feed-url]     check for an update; if there is one, download, check and install it";

fn init_logging(to_stderr: bool) -> tracing_appender::non_blocking::WorkerGuard {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};
    let dir = config::data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("subordinate")
        .filename_suffix("log")
        .max_log_files(14)
        .build(&dir)
        .unwrap_or_else(|_| tracing_appender::rolling::never(&dir, "subordinate.log"));
    let (nb, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env("SUBORDINATE_LOG").unwrap_or_else(|_| EnvFilter::new("info,ort=warn,wgpu=warn,eframe=warn,egui_winit=warn"));
    let file_layer = fmt::layer().with_writer(nb).with_ansi(false).with_target(false);
    let reg = tracing_subscriber::registry().with(filter).with(file_layer);
    if to_stderr {
        reg.with(fmt::layer().with_writer(std::io::stderr).with_target(false)).init();
    } else {
        reg.init();
    }
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        tracing::error!("panic: {info}\n{bt}");
    }));
    guard
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cli = args.iter().any(|a| a.starts_with("--"));
    if cli {
        platform::attach_parent_console();
    }
    platform::suppress_error_dialogs();
    let _guard = init_logging(cli);
    tracing::info!("subordinate {} starting, exe dir {}, data dir {}{}", env!("CARGO_PKG_VERSION"), config::exe_dir().display(), config::data_dir().display(), if config::is_portable() { " (portable)" } else { "" });

    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return;
    }
    if args.iter().any(|a| a == "--list-devices") {
        for d in audio::list_input_devices() {
            println!("{d}");
        }
        return;
    }
    if args.iter().any(|a| a == "--update") {
        let url = arg_value(&args, "--update").filter(|u| !u.starts_with("--")).unwrap_or_else(|| Config::load().updates.url);
        std::process::exit(match update::update_now(&url) {
            Ok(msg) => {
                println!("{msg}");
                0
            }
            Err(e) => {
                eprintln!("update failed: {e:#}");
                1
            }
        });
    }
    if args.iter().any(|a| a == "--list-displays") {
        for m in platform::monitors() {
            println!("{}", m.label());
        }
        return;
    }
    let cfg = Config::load();
    let result = if let Some(src) = arg_value(&args, "--bench") {
        let b = bench::BenchArgs {
            source: src,
            engine: arg_value(&args, "--engine").and_then(|e| EngineKind::parse(&e)),
            fast: args.iter().any(|a| a == "--fast"),
            seconds: arg_value(&args, "--seconds").and_then(|s| s.parse().ok()).unwrap_or(60.0),
            device: arg_value(&args, "--device"),
            channel: arg_value(&args, "--channel").and_then(|s| s.parse().ok()),
            second_pass: if args.iter().any(|a| a == "--no-second-pass") { Some(false) } else if args.iter().any(|a| a == "--second-pass") { Some(true) } else { None },
        };
        bench::run(b, cfg)
    } else {
        app::run(cfg, arg_value(&args, "--play"))
    };
    if let Err(e) = result {
        tracing::error!("fatal: {e:#}");
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
