#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod startup_diagnostics;

use tracing::error;

fn main() {
    let started_at = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();

    if args.len() == 2 && args[1] == "--apply-launcher-update" {
        if let Err(err) = crab_launcher::services::updates::run_helper() {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }

    if args.len() == 2 && (args[1] == "--version" || args[1] == "-V") {
        println!("crab-launcher {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    // Modo supervisor headless: usado quando "Close Launcher" está ativo.
    // Monitora o processo do Minecraft sem iniciar a interface Slint.
    if args.len() == 2 && args[1] == "--supervise" {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to initialize Tokio runtime for supervisor");
        let res =
            runtime.block_on(crab_launcher::core::launch::supervisor::run_supervisor_from_stdin());
        if res.is_err() {
            std::process::exit(1);
        }
        return;
    }

    startup_diagnostics::init_logging();

    let t_rt = std::time::Instant::now();
    let worker_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 4))
        .unwrap_or(2);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .max_blocking_threads(8)
        .thread_name("crab-worker")
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");
    tracing::info!(
        "[startup] +{:>5}ms | step={:>4}ms | tokio_runtime_init (workers={})",
        started_at.elapsed().as_millis(),
        t_rt.elapsed().as_millis(),
        worker_threads
    );

    if let Err(err) = app::run(runtime.handle().clone(), started_at) {
        error!("Application error: {err}");
        std::process::exit(1);
    }
}
