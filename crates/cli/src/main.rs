//! sharee-cli — the engine without a window. Handy for scripting, testing on a second
//! PC, benchmarking, and checking the Bluetooth / Wi-Fi Direct radios.

use anyhow::{anyhow, bail, Result};
use clap::{Parser, Subcommand};
use sharee_core::settings::ReceiveMode;
use sharee_core::util::{format_bytes, format_speed};
use sharee_core::*;
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

mod bench;
#[cfg(windows)]
mod radios;

#[derive(Parser)]
#[command(name = "sharee-cli", version, about = "Sharee command line")]
struct Cli {
    /// Settings/identity folder (default: %APPDATA%\Sharee). Use a different one to
    /// run a second instance on the same PC.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// TCP port override (0 = any).
    #[arg(long, global = true)]
    port: Option<u16>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show this device's name, ID, port and fingerprint.
    Info,
    /// Receive files. Prompts for each request unless --accept-all.
    Serve {
        #[arg(long)]
        accept_all: bool,
        /// Save folder override.
        #[arg(long)]
        save: Option<PathBuf>,
    },
    /// List devices found on the local network.
    List {
        #[arg(long, default_value_t = 6)]
        secs: u64,
    },
    /// Send files/folders (and/or text) to a device.
    Send {
        /// Device ID prefix, device name, or ip:port.
        target: String,
        paths: Vec<PathBuf>,
        #[arg(long)]
        text: Option<String>,
    },
    /// Measure engine throughput: two engines in this process send PATHS (or a
    /// generated single file of --size-mb) over loopback or a simulated link.
    Bench {
        paths: Vec<PathBuf>,
        #[arg(long, default_value_t = 2048)]
        size_mb: u64,
        /// Parallel streams (0 = auto).
        #[arg(long, default_value_t = 0)]
        streams: u8,
        /// Chunk size in KiB (0 = settings default).
        #[arg(long, default_value_t = 0)]
        chunk_kb: u32,
        /// Simulate a link of this many Mbit/s (0 = plain loopback).
        #[arg(long, default_value_t = 0.0)]
        link_mbit: f64,
        /// Round-trip time of the simulated link, ms.
        #[arg(long, default_value_t = 0.0)]
        rtt_ms: f64,
        #[arg(long, default_value_t = 1)]
        runs: u32,
        /// Name printed on RESULT lines.
        #[arg(long, default_value = "bench")]
        label: String,
    },
    /// Create benchmark data: FILES files of random data totalling TOTAL_MB.
    Gen {
        dir: PathBuf,
        #[arg(long, default_value_t = 3000)]
        files: u32,
        #[arg(long, default_value_t = 9000)]
        total_mb: u64,
        #[arg(long, default_value_t = 4)]
        min_kb: u64,
        #[arg(long, default_value_t = 65536)]
        max_kb: u64,
    },
    /// Copy PATHS with the OS file copy to measure the disk-only ceiling.
    DiskCopy { paths: Vec<PathBuf> },
    /// Raw TCP throughput (no encryption, no disk): `netbench serve` on one PC, then
    /// `netbench <ip>` on the other. Without a target: in-process loopback / --link-mbit.
    Netbench {
        target: Option<String>,
        #[arg(long, default_value_t = 47805)]
        bench_port: u16,
        /// Streams (0 = try 1, 2, 4 and 8).
        #[arg(long, default_value_t = 0)]
        streams: usize,
        #[arg(long, default_value_t = 8.0)]
        secs: f64,
        #[arg(long, default_value_t = 0.0)]
        link_mbit: f64,
        #[arg(long, default_value_t = 0.0)]
        rtt_ms: f64,
        /// Leave socket buffers to Windows auto-tuning instead of 4 MiB.
        #[arg(long)]
        os_buffers: bool,
    },
    /// Windows radio diagnostics (Bluetooth LE, Wi-Fi Direct, Bluetooth RFCOMM).
    #[cfg(windows)]
    #[command(subcommand)]
    Radio(radios::RadioCmd),
}

fn init_logs() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).init();
}

pub async fn start(cli_config: &Option<PathBuf>, port: Option<u16>, discovery: bool) -> Result<(Engine, tokio::sync::mpsc::UnboundedReceiver<EngineEvent>)> {
    let root = cli_config.clone().unwrap_or_else(AppPaths::default_root);
    let paths = AppPaths::new(root)?;
    Engine::start(paths, StartOptions { port, discovery }).await
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logs();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Info => {
            let (e, _rx) = start(&cli.config, cli.port, false).await?;
            let s = e.settings();
            println!("Name:        {}", s.device_name);
            println!("Device ID:   {}", e.device_id());
            println!("Fingerprint: {}", e.fingerprint_display());
            println!("TCP port:    {}", e.port());
            println!("Receiving:   {}", s.effective_receive_mode().label());
            println!("Save folder: {}", s.save_dir.display());
            println!("Config:      {}", e.paths().root.display());
            for l in sharee_core::netif::local_interfaces() {
                println!(
                    "Network:     {}/{}  {} Mbit/s{}",
                    l.ip,
                    l.prefix,
                    l.mbps,
                    if l.wired { " (wired)" } else if l.wireless { " (Wi-Fi, ranked at half)" } else { "" }
                );
            }
        }
        Cmd::Serve { accept_all, save } => serve(&cli.config, cli.port, accept_all, save).await?,
        Cmd::List { secs } => {
            let (e, _rx) = start(&cli.config, cli.port, true).await?;
            println!("Looking for devices for {secs}s…");
            tokio::time::sleep(Duration::from_secs(secs)).await;
            print_peers(&e.peers());
        }
        Cmd::Send { target, paths, text } => send(&cli.config, cli.port, target, paths, text).await?,
        Cmd::Bench { paths, size_mb, streams, chunk_kb, link_mbit, rtt_ms, runs, label } => {
            bench::bench(bench::BenchOpts { paths, size_mb, streams, chunk_kb, link_mbit, rtt_ms, runs, label }).await?
        }
        Cmd::Gen { dir, files, total_mb, min_kb, max_kb } => bench::gen(&dir, files, total_mb, min_kb, max_kb)?,
        Cmd::DiskCopy { paths } => bench::disk_copy(&paths)?,
        Cmd::Netbench { target, bench_port, streams, secs, link_mbit, rtt_ms, os_buffers } => {
            bench::netbench(target, bench_port, streams, secs, link_mbit, rtt_ms, os_buffers).await?
        }
        #[cfg(windows)]
        Cmd::Radio(cmd) => radios::run(cmd, &cli.config, cli.port).await?,
    }
    Ok(())
}

fn print_peers(peers: &[Peer]) {
    if peers.is_empty() {
        println!("No devices found. Is Sharee running on the other PC, on the same network, and allowed through the firewall?");
        return;
    }
    println!("{:<18} {:<24} {:<8} {}", "DEVICE ID", "NAME", "SIGNAL", "LINKS / ADDRESSES");
    for p in peers {
        let mut links = Vec::new();
        if p.has_lan() {
            links.push(format!("LAN {}", p.addrs().iter().map(|a| a.to_string()).collect::<Vec<_>>().join(",")));
        }
        if p.has_ble() {
            links.push("BLE".into());
        }
        if p.has_wfd() {
            links.push("Wi-Fi Direct".into());
        }
        if p.has_bt() {
            links.push("Bluetooth".into());
        }
        println!(
            "{:<18} {:<24} {:<8} {}",
            p.id,
            p.name,
            p.rssi.map(|r| format!("{r} dBm")).unwrap_or_default(),
            links.join("  ")
        );
    }
}

async fn serve(config: &Option<PathBuf>, port: Option<u16>, accept_all: bool, save: Option<PathBuf>) -> Result<()> {
    let (e, mut rx) = start(config, port, true).await?;
    let mut s = e.settings();
    if let Some(dir) = save {
        s.save_dir = dir;
    }
    if s.effective_receive_mode() == ReceiveMode::Off {
        s.receive_mode = ReceiveMode::Everyone;
    }
    e.update_settings(s.clone())?;
    println!(
        "Receiving as “{}” ({}) on port {} → {}",
        s.device_name,
        e.device_id(),
        e.port(),
        s.save_dir.display()
    );
    #[cfg(windows)]
    let _radios = radios::start_background(&e).await;
    println!("Press Ctrl+C to stop.");
    let mut started: std::collections::HashMap<TransferId, (bench::ProcStats, bench::MemSampler)> = Default::default();
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            ev = rx.recv() => {
                let Some(ev) = ev else { break };
                match ev {
                    EngineEvent::Incoming(r) => {
                        println!(
                            "\n{} wants to send {} ({}, {} files) over {}. Code {}",
                            r.peer_name, r.title, format_bytes(r.total_bytes), r.file_count, r.link.label(), r.code
                        );
                        let accept = if accept_all {
                            true
                        } else {
                            let e2 = e.clone();
                            let id = r.transfer;
                            tokio::task::spawn_blocking(move || {
                                print!("Accept? [y/N/t=trust] ");
                                let _ = std::io::stdout().flush();
                                let mut line = String::new();
                                let _ = std::io::stdin().read_line(&mut line);
                                let l = line.trim().to_lowercase();
                                if l == "t" {
                                    e2.respond(id, Decision { accept: true, trust: true, save_dir: None });
                                    return None;
                                }
                                Some(l == "y" || l == "yes")
                            }).await?.unwrap_or(true)
                        };
                        e.respond(r.transfer, if accept { Decision::accept() } else { Decision::decline() });
                    }
                    EngineEvent::TextReceived { from, text } => println!("Text from {from}: {text}"),
                    EngineEvent::Started(i) => {
                        println!("{} {} — {}", if i.incoming { "⇣" } else { "⇡" }, i.title, i.peer_name);
                        started.insert(i.id, (bench::proc_stats(), bench::MemSampler::start()));
                    }
                    EngineEvent::Progress(p) => {
                        let pct = if p.total > 0 { p.done as f64 * 100.0 / p.total as f64 } else { 0.0 };
                        print!("\r  {:>5.1}%  {:>12}  {}        ", pct, format_speed(p.speed), p.state.label());
                        let _ = std::io::stdout().flush();
                    }
                    EngineEvent::Finished(r) => {
                        println!(
                            "\n  {} — {} ({} in {:.1}s, avg {}) {}",
                            r.state.label(), r.title, format_bytes(r.moved_bytes), r.duration_secs,
                            format_speed(r.moved_bytes as f64 / r.duration_secs.max(0.001)), r.message
                        );
                        if let Some((p0, mem)) = started.remove(&r.id) {
                            print_proc_stats(p0, mem, r.duration_secs);
                        }
                    }
                    EngineEvent::Warning(w) => println!("Warning: {w}"),
                    _ => {}
                }
            }
        }
    }
    e.shutdown();
    Ok(())
}

async fn resolve_target(e: &Engine, target: &str) -> Result<(Route, Option<DeviceId>, String)> {
    if let Ok(addr) = target.parse::<SocketAddr>() {
        return Ok((Route::Tcp { addrs: vec![addr], link: LinkKind::Lan }, None, target.to_string()));
    }
    println!("Looking for “{target}”…");
    let t = target.to_lowercase();
    for _ in 0..40 {
        if let Some(p) = e
            .peers()
            .into_iter()
            .find(|p| p.id.to_hex().starts_with(&t) || p.name.to_lowercase() == t)
        {
            if p.addrs().is_empty() {
                bail!("{} is nearby but not on this network (use the app for Wi-Fi Direct)", p.name);
            }
            return Ok((Route::Tcp { addrs: p.addrs(), link: LinkKind::Lan }, Some(p.id), p.name));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err(anyhow!("device “{target}” not found on the network"))
}

pub async fn run_send(e: &Engine, rx: &mut tokio::sync::mpsc::UnboundedReceiver<EngineEvent>, req: SendRequest) -> Result<()> {
    let id = e.send(req)?;
    let p0 = bench::proc_stats();
    let mem = bench::MemSampler::start();
    let mut code_shown = false;
    while let Some(ev) = rx.recv().await {
        match ev {
            EngineEvent::Progress(p) if p.id == id => {
                if let (false, Some(c)) = (code_shown, &p.code) {
                    if p.state == TransferState::WaitingForAccept {
                        println!("Waiting for {} to accept (code {c})…", p.peer_name);
                        code_shown = true;
                    }
                }
                if p.state == TransferState::Transferring {
                    let pct = if p.total > 0 { p.done as f64 * 100.0 / p.total as f64 } else { 100.0 };
                    print!("\r  {:>5.1}%  {:>12}   ", pct, format_speed(p.speed));
                    let _ = std::io::stdout().flush();
                }
            }
            EngineEvent::Finished(r) if r.id == id => {
                println!(
                    "\n{} — {} ({} in {:.1}s, avg {}) {}",
                    r.state.label(),
                    r.title,
                    format_bytes(r.moved_bytes),
                    r.duration_secs,
                    format_speed(r.moved_bytes as f64 / r.duration_secs.max(0.001)),
                    r.message
                );
                print_proc_stats(p0, mem, r.duration_secs);
                if r.state != TransferState::Done {
                    std::process::exit(2);
                }
                return Ok(());
            }
            _ => {}
        }
    }
    Ok(())
}

async fn send(config: &Option<PathBuf>, port: Option<u16>, target: String, paths: Vec<PathBuf>, text: Option<String>) -> Result<()> {
    let (e, mut rx) = start(config, port, true).await?;
    let (route, expect, name) = resolve_target(&e, &target).await?;
    run_send(&e, &mut rx, SendRequest { route, expect, peer_name: name, paths, text }).await
}

/// CPU and memory used by this process during one transfer.
fn print_proc_stats(p0: bench::ProcStats, mem: bench::MemSampler, secs: f64) {
    let cpu = bench::proc_stats().cpu_secs - p0.cpu_secs;
    let (ws, private) = mem.finish();
    println!(
        "  CPU {:.1}s ({:.0}% of one core, {:.1}% of this PC) · peak memory {} (private {})",
        cpu,
        cpu / secs.max(0.001) * 100.0,
        cpu / secs.max(0.001) / bench::cpus() * 100.0,
        format_bytes(ws),
        format_bytes(private)
    );
}
