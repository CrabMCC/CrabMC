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
        println!("crabmc {}", env!("CARGO_PKG_VERSION"));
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
    let cli_backend = parse_cli_backend(&args);
    if let Err(err) = select_backend(started_at, cli_backend.as_deref()) {
        error!("Failed to initialize requested Slint backend: {err}");
        eprintln!("Failed to initialize requested Slint backend: {err}");
        std::process::exit(1);
    }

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

    let cli_launch = parse_cli_launch_request(&args);
    if let Err(err) = app::run(runtime.handle().clone(), started_at, cli_launch) {
        error!("Application error: {err}");
        std::process::exit(1);
    }
}

fn parse_cli_launch_request(args: &[String]) -> Option<app::DirectLaunchRequest> {
    let mut instance_id: Option<String> = None;
    let mut account_id: Option<String> = None;
    let mut server_address: Option<String> = None;
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if let Some(val) = arg.strip_prefix("--launch=") {
            if !val.trim().is_empty() {
                instance_id = Some(val.trim().to_string());
            }
        } else if arg == "--launch" {
            if let Some(val) = iter.next().filter(|v| !v.trim().is_empty()) {
                instance_id = Some(val.trim().to_string());
            }
        } else if let Some(val) = arg.strip_prefix("--account=") {
            if !val.trim().is_empty() {
                account_id = Some(val.trim().to_string());
            }
        } else if arg == "--account" {
            if let Some(val) = iter.next().filter(|v| !v.trim().is_empty()) {
                account_id = Some(val.trim().to_string());
            }
        } else if let Some(val) = arg.strip_prefix("--server=") {
            if !val.trim().is_empty() {
                server_address = Some(val.trim().to_string());
            }
        } else if arg == "--server" {
            if let Some(val) = iter.next().filter(|v| !v.trim().is_empty()) {
                server_address = Some(val.trim().to_string());
            }
        }
    }
    instance_id.map(|id| app::DirectLaunchRequest {
        instance_id: id,
        account_id,
        server_address,
    })
}

fn parse_cli_backend(args: &[String]) -> Option<String> {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if let Some(value) = arg.strip_prefix("--backend=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        } else if arg == "--backend" {
            if let Some(value) = iter.next() {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

/// Seleciona o backend Slint em tempo de execução antes da criação de qualquer janela.
///
/// Prioridade:
/// 1. `--backend <spec>` (ex.: `--backend qt`, `--backend winit-software`, `--backend winit-femtovg`)
/// 2. `SLINT_BACKEND=<spec>`
/// 3. Padrão: `winit-software`
///
/// Quando um backend específico é solicitado explicitamente (como `qt`), a seleção é validada
/// via `slint::BackendSelector::select()` e falha explicitamente se indisponível, evitando
/// fallback silencioso para Winit.
fn select_backend(
    started_at: std::time::Instant,
    cli_override: Option<&str>,
) -> Result<(), String> {
    let t_sel = std::time::Instant::now();
    let (requested, source) = if let Some(cli) = cli_override {
        (Some(cli.to_string()), "--backend")
    } else if let Some(env_val) = std::env::var("SLINT_BACKEND")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        (Some(env_val), "SLINT_BACKEND")
    } else {
        (None, "default")
    };

    if let Some(spec) = requested {
        let lower = spec.to_ascii_lowercase();
        let (backend_name, renderer_name): (Option<&str>, Option<&str>) =
            if let Some((b, r)) = lower.split_once('-') {
                (Some(b), Some(r))
            } else {
                match lower.as_str() {
                    "qt" | "winit" | "linuxkms" => (Some(lower.as_str()), None),
                    "software" | "femtovg" | "skia" => (None, Some(lower.as_str())),
                    _ => (Some(lower.as_str()), None),
                }
            };

        if backend_name == Some("qt") && !cfg!(feature = "backend-qt") {
            return Err(format!(
                "requested={spec} (source={source}): this build was compiled without the optional `backend-qt` Cargo feature; rebuild with `--features backend-qt`"
            ));
        }

        let mut selector = slint::BackendSelector::new();
        if let Some(b) = backend_name {
            selector = selector.backend_name(b.into());
        }
        if let Some(r) = renderer_name {
            selector = selector.renderer_name(r.into());
        }

        selector.select().map_err(|err| {
            let hint = if backend_name == Some("qt") {
                if cfg!(feature = "backend-qt") {
                    " (Ensure Qt 6 development packages such as `qt6-qtbase-devel` / `qmake6` were installed when building CrabMC.)"
                } else {
                    " (This build was compiled without the optional `backend-qt` Cargo feature; rebuild with `--features backend-qt`.)"
                }
            } else {
                ""
            };
            format!("requested={spec} (source={source}): {err}{hint}")
        })?;

        tracing::info!(
            "[startup] +{:>5}ms | step={:>4}ms | slint_backend (requested={}, backend={:?}, renderer={:?}, source={}, verified=true)",
            started_at.elapsed().as_millis(),
            t_sel.elapsed().as_millis(),
            spec,
            backend_name,
            renderer_name,
            source
        );
        return Ok(());
    }

    match slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
    {
        Ok(()) => {
            tracing::info!(
                "[startup] +{:>5}ms | step={:>4}ms | slint_backend (backend=winit-software, source=default, verified=true)",
                started_at.elapsed().as_millis(),
                t_sel.elapsed().as_millis()
            );
        }
        Err(err) => {
            tracing::warn!(
                "[startup] +{:>5}ms | step={:>4}ms | slint_backend fallback (requested=winit-software, error={})",
                started_at.elapsed().as_millis(),
                t_sel.elapsed().as_millis(),
                err
            );
        }
    }
    Ok(())
}
