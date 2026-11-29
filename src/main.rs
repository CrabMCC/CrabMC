#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;

use tracing::error;
use tracing_subscriber::EnvFilter;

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
        let runtime = tokio::runtime::Builder::new_multi_thread()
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

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("crab_launcher=info,warn")),
        )
        .init();

    let t_rt = std::time::Instant::now();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");
    tracing::info!(
        "[startup] +{:>5}ms | step={:>4}ms | tokio_runtime_init",
        started_at.elapsed().as_millis(),
        t_rt.elapsed().as_millis()
    );

    if let Err(err) = app::run(runtime.handle().clone(), started_at) {
        error!("Application error: {err}");
        std::process::exit(1);
    }
}
