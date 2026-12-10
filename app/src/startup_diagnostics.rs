use std::fs::OpenOptions;
use std::io::{self, Write};
use std::sync::OnceLock;
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::FmtSpan;

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CRAB_STARTUP_LOG").is_some())
}

pub fn init_logging() {
    let subscriber = tracing_subscriber::fmt().with_env_filter(
        EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| EnvFilter::new("crabmc=info,crab_launcher=info,warn")),
    );
    if let Some(path) = std::env::var_os("CRAB_STARTUP_LOG") {
        match open_writer(path.as_ref()) {
            Ok(sender) => {
                subscriber
                    .with_ansi(false)
                    .with_span_events(FmtSpan::NEW | FmtSpan::CLOSE)
                    .with_writer(move || LogLine {
                        sender: sender.clone(),
                        bytes: Vec::new(),
                    })
                    .init();
                return;
            }
            Err(err) => {
                subscriber.init();
                tracing::warn!("Could not open startup diagnostic log: {err}");
                return;
            }
        }
    }
    subscriber.init();
}

fn open_writer(path: &std::path::Path) -> io::Result<SyncSender<Vec<u8>>> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let (sender, receiver) = mpsc::sync_channel::<Vec<u8>>(1024);
    std::thread::Builder::new()
        .name("crab-startup-log".into())
        .spawn(move || {
            for line in receiver {
                if file.write_all(&line).is_err() {
                    break;
                }
            }
        })?;
    Ok(sender)
}

struct LogLine {
    sender: SyncSender<Vec<u8>>,
    bytes: Vec<u8>,
}

impl Write for LogLine {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LogLine {
    fn drop(&mut self) {
        // Mesmo se o disco travar, o diagnóstico não pode bloquear a interface.
        let _ = self.sender.try_send(std::mem::take(&mut self.bytes));
    }
}

pub fn stage(name: &'static str) -> tracing::Span {
    if enabled() {
        tracing::info_span!(target: "crab_launcher::startup", "startup_stage", stage = name)
    } else {
        tracing::Span::none()
    }
}

pub fn window_open(window: &'static str) -> tracing::Span {
    if enabled() {
        tracing::info_span!(target: "crab_launcher::startup", "ui.open_window", window)
    } else {
        tracing::Span::none()
    }
}

pub fn monitor(
    rt: &tokio::runtime::Handle,
    label: &'static str,
    first_frame: bool,
    start: Instant,
) {
    if !enabled() {
        return;
    }
    let anchor = Instant::now();
    tracing::info!(
        target: "crab_launcher::startup",
        window = label, first_frame, since_launch_ms = start.elapsed().as_millis() as u64,
        "Event loop measurement started"
    );
    rt.spawn(async move {
        let deadline = anchor + Duration::from_secs(12);
        let mut samples = Vec::new();
        while Instant::now() < deadline {
            let sent = Instant::now();
            let (reply, mut result) = tokio::sync::oneshot::channel();
            if slint::invoke_from_event_loop(move || {
                let _ = reply.send(Instant::now());
            })
            .is_err()
            {
                break;
            }
            let delay = loop {
                match tokio::time::timeout(Duration::from_millis(250), &mut result).await {
                    Ok(Ok(dispatched)) => break Some(dispatched.saturating_duration_since(sent)),
                    Ok(Err(_)) => break None,
                    Err(_) => {
                        tracing::warn!(
                            target: "crab_launcher::startup",
                            window = label, queued_ms = sent.elapsed().as_millis() as u64,
                            since_launch_ms = start.elapsed().as_millis() as u64,
                            "Slint event still waiting to be dispatched"
                        );
                        if Instant::now() >= deadline {
                            break None;
                        }
                    }
                }
            };
            let Some(delay) = delay else { break };
            let delay_ms = delay.as_secs_f64() * 1000.0;
            if samples.is_empty() || delay >= Duration::from_millis(50) {
                tracing::info!(
                    target: "crab_launcher::startup",
                    window = label, delay_ms, first_dispatch = samples.is_empty(),
                    since_launch_ms = (sent + delay).duration_since(start).as_millis() as u64,
                    "Slint event dispatched"
                );
            }
            samples.push(delay_ms);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if !samples.is_empty() {
            let first_dispatch_ms = samples[0];
            samples.sort_unstable_by(f64::total_cmp);
            tracing::info!(
                target: "crab_launcher::startup",
                window = label, first_frame, samples = samples.len(), first_dispatch_ms,
                p95_ms = samples[(samples.len() * 95).div_ceil(100) - 1],
                max_ms = samples[samples.len() - 1],
                "Slint event loop latency summary"
            );
        }
        log_memory_snapshot("after_event_loop_window");
    });
}

/// Logs a lightweight process memory and thread snapshot when `CRAB_STARTUP_LOG` is active.
/// No-op with zero overhead in normal runs.
pub fn log_memory_snapshot(event: &'static str) {
    if !enabled() {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            let mut vm_rss_kb: u64 = 0;
            let mut rss_anon_kb: u64 = 0;
            let mut threads: u64 = 0;
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    vm_rss_kb = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("RssAnon:") {
                    rss_anon_kb = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("Threads:") {
                    threads = rest
                        .split_whitespace()
                        .next()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                }
            }
            tracing::info!(
                target: "crab_launcher::startup",
                event,
                vm_rss_kb,
                rss_anon_kb,
                threads,
                "process.memory_snapshot"
            );
            return;
        }
    }
    tracing::info!(
        target: "crab_launcher::startup",
        event,
        "process.memory_snapshot"
    );
}
