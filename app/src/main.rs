#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod startup_diagnostics;

use tracing::error;

pub(crate) static NATIVE_POPUPS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn set_platform_process_identity() {
    #[cfg(target_os = "linux")]
    {
        // Linux PR_SET_NAME (15) sets /proc/self/comm to "crabrun" (max 15 chars + NUL).
        const PR_SET_NAME: std::ffi::c_int = 15;
        unsafe extern "C" {
            fn prctl(
                option: std::ffi::c_int,
                arg2: std::ffi::c_ulong,
                arg3: std::ffi::c_ulong,
                arg4: std::ffi::c_ulong,
                arg5: std::ffi::c_ulong,
            ) -> std::ffi::c_int;
        }
        let name = b"crabrun\0";
        // SAFETY: `name` is a valid NUL-terminated static byte string for PR_SET_NAME.
        unsafe {
            prctl(PR_SET_NAME, name.as_ptr() as std::ffi::c_ulong, 0, 0, 0);
        }
    }
}

fn main() -> std::process::ExitCode {
    set_platform_process_identity();
    #[cfg(target_os = "linux")]
    crab_launcher::platform::desktop_bridge::configure_linux_qt_platform_theme();
    let started_at = std::time::Instant::now();
    let args: Vec<String> = std::env::args().collect();

    if args.len() == 2 && args[1] == "--apply-launcher-update" {
        if let Err(err) = crab_launcher::services::updates::run_helper() {
            eprintln!("{err}");
            return std::process::ExitCode::FAILURE;
        }
        return std::process::ExitCode::SUCCESS;
    }

    if args.len() == 2 && (args[1] == "--version" || args[1] == "-V") {
        println!(
            "crabmc {}",
            crab_launcher::core::version::display_launcher_version()
        );
        return std::process::ExitCode::SUCCESS;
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
            return std::process::ExitCode::FAILURE;
        }
        return std::process::ExitCode::SUCCESS;
    }

    // Wayland chooses the decoration plugin during Qt initialization.
    let paths = match crab_launcher::platform::paths::AppPaths::resolve() {
        Ok(paths) => paths,
        Err(err) => {
            eprintln!("Failed to resolve application paths: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let startup_config = crab_launcher::services::storage::load_config_sync(&paths);
    #[cfg(target_os = "linux")]
    if startup_config.0.appearance.custom_launcher_decorations
        && crab_launcher::platform::desktop_bridge::is_qt_bridge_available()
    {
        // SAFETY: before logging, Qt and Tokio spawn any threads.
        unsafe { std::env::set_var("QT_WAYLAND_DECORATION", "bradient") };
    } else {
        // SAFETY: before logging, Qt and Tokio spawn any threads.
        // Clear any inherited `QT_WAYLAND_DECORATION` (e.g. after restarting from
        // custom title bars) so Qt restores native system window decorations.
        unsafe { std::env::remove_var("QT_WAYLAND_DECORATION") };
    }
    startup_diagnostics::init_logging();
    let cli_backend = parse_cli_backend(&args);
    if let Err(err) = select_backend(started_at, cli_backend.as_deref()) {
        error!("Failed to initialize requested Slint backend: {err}");
        eprintln!("Failed to initialize requested Slint backend: {err}");
        return std::process::ExitCode::FAILURE;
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

    let result = app::run(runtime.handle().clone(), started_at, paths, startup_config);
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    if let Err(err) = result {
        error!("Application error: {err}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

fn parse_cli_backend(args: &[String]) -> Option<String> {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if let Some(value) = arg.strip_prefix("--backend=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        } else if arg == "--backend"
            && let Some(value) = iter.next()
        {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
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
/// 3. Padrão: Qt, com Winit Software caso o backend Qt não tenha sido compilado.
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
                "requested={spec} (source={source}): this build was compiled without the `backend-qt` Cargo feature; rebuild with `--features backend-qt`"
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
                    " (This build was compiled without the `backend-qt` Cargo feature; rebuild with `--features backend-qt`.)"
                }
            } else {
                ""
            };
            format!("requested={spec} (source={source}): {err}{hint}")
        })?;

        let _ = NATIVE_POPUPS.set(backend_name == Some("qt"));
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

    let qt_compiled = crab_launcher::platform::desktop_bridge::is_qt_bridge_available();

    if qt_compiled {
        match slint::BackendSelector::new()
            .backend_name("qt".into())
            .select()
        {
            Ok(()) => {
                let _ = NATIVE_POPUPS.set(true);
                tracing::info!(
                    "[startup] +{:>5}ms | step={:>4}ms | slint_backend (backend=qt, source=default, verified=true)",
                    started_at.elapsed().as_millis(),
                    t_sel.elapsed().as_millis()
                );
                return Ok(());
            }
            Err(err) => {
                tracing::warn!("Qt backend unavailable, falling back to Winit Software: {err}")
            }
        }
    }

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
        .map_err(|err| format!("requested=winit-software (source=default): {err}"))?;
    tracing::info!(
        "[startup] +{:>5}ms | step={:>4}ms | slint_backend (backend=winit-software, source=default, verified=true)",
        started_at.elapsed().as_millis(),
        t_sel.elapsed().as_millis()
    );
    Ok(())
}
