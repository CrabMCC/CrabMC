use crate::core::config::LauncherConfig;
use crate::error::{LauncherError, Result};
use crate::platform::paths::AppPaths;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::path::Path;
use tokio::fs;
use tracing::warn;

/// Garante que toda a estrutura de diretórios base do launcher exista no disco.
pub async fn ensure_base_directories(paths: &AppPaths) -> Result<()> {
    let dirs = [
        paths.config_dir.clone(),
        paths.cache_dir.clone(),
        paths.instances_dir(),
        paths.assets_indexes_dir(),
        paths.assets_objects_dir(),
        paths.libraries_dir(),
        paths.versions_dir(),
        paths.runtimes_dir(),
        paths.logs_dir(),
    ];

    for dir in dirs {
        fs::create_dir_all(&dir)
            .await
            .map_err(|source| LauncherError::Io { path: dir, source })?;
    }

    Ok(())
}

/// Escreve um arquivo JSON de forma segura usando arquivo temporário + rename
/// para evitar corrupção em caso de encerramento inesperado.
pub async fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .await
            .map_err(|source| LauncherError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
    }

    let bytes = serde_json::to_vec_pretty(value)?;
    let tmp_path = path.with_extension("json.tmp");

    fs::write(&tmp_path, bytes)
        .await
        .map_err(|source| LauncherError::Io {
            path: tmp_path.clone(),
            source,
        })?;

    fs::rename(&tmp_path, path)
        .await
        .map_err(|source| LauncherError::Io {
            path: path.to_path_buf(),
            source,
        })?;

    Ok(())
}

/// Lê e desserializa um arquivo JSON do disco.
pub async fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = fs::read(path).await.map_err(|source| LauncherError::Io {
        path: path.to_path_buf(),
        source,
    })?;

    serde_json::from_slice(&bytes).map_err(|source| LauncherError::JsonParse {
        path: path.to_path_buf(),
        source,
    })
}

async fn has_existing_launcher_data(paths: &AppPaths) -> bool {
    if paths.accounts_file().exists() || paths.groups_file().exists() {
        return true;
    }
    let Ok(mut entries) = fs::read_dir(paths.instances_dir()).await else {
        return false;
    };
    matches!(entries.next_entry().await, Ok(Some(_)))
}

/// Carrega `config.json`. Caso não exista ou esteja corrompido, retorna a configuração padrão.
pub async fn load_config(paths: &AppPaths) -> LauncherConfig {
    let path = paths.config_file();
    if !path.exists() {
        let mut default = LauncherConfig::default();
        if !has_existing_launcher_data(paths).await {
            default.setup = crate::core::config::SetupSettings::initial();
        }
        if let Err(err) = write_json_atomic(&path, &default).await {
            warn!("Failed to write initial config.json: {err}");
        }
        return default;
    }

    match read_json::<LauncherConfig>(&path).await {
        Ok(mut cfg) => {
            if cfg.migrate()
                && let Err(err) = write_json_atomic(&path, &cfg).await
            {
                warn!("Failed to persist migrated config.json: {err}");
            }
            cfg
        }
        Err(err) => {
            warn!(
                "Invalid or corrupted config.json at {}: {err}. Falling back to defaults.",
                path.display()
            );
            LauncherConfig::default()
        }
    }
}

/// Carrega `config.json` de forma síncrona rápida para o bootstrap imediato da interface.
/// Returns the configuration, whether it needs persisting, and whether the original file could not be read.
pub fn load_config_sync(paths: &AppPaths) -> (LauncherConfig, bool, bool) {
    let path = paths.config_file();
    if !path.exists() {
        let mut default = LauncherConfig::default();
        if !has_existing_launcher_data_sync(paths) {
            default.setup = crate::core::config::SetupSettings::initial();
        }
        return (default, true, false);
    }

    match std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<LauncherConfig>(&bytes).ok())
    {
        Some(mut cfg) => {
            let migrated = cfg.migrate();
            (cfg, migrated, false)
        }
        None => {
            warn!(
                "Invalid or corrupted config.json at {}. Falling back to defaults.",
                path.display()
            );
            (LauncherConfig::default(), false, true)
        }
    }
}

fn has_existing_launcher_data_sync(paths: &AppPaths) -> bool {
    if paths.accounts_file().exists() || paths.groups_file().exists() {
        return true;
    }
    let Ok(mut entries) = std::fs::read_dir(paths.instances_dir()) else {
        return false;
    };
    matches!(entries.next(), Some(Ok(_)))
}

static CONFIG_QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CONFIG_WRITE: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

fn write_config_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(path)?;
        Ok(())
    };
    write().map_err(|source| LauncherError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Persiste `config.json`.
pub async fn save_config(paths: &AppPaths, config: &LauncherConfig) -> Result<()> {
    let _order = CONFIG_QUEUE.lock().await;
    let path = paths.config_file();
    let bytes = serde_json::to_vec_pretty(config)?;
    tokio::task::spawn_blocking(move || {
        let closed = CONFIG_WRITE
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if *closed {
            return Ok(());
        }
        write_config_bytes(&path, &bytes)
    })
    .await
    .map_err(|error| LauncherError::Launch(format!("Configuration writer stopped: {error}")))?
}

/// Flushes the last UI snapshot independently of the runtime's blocking pool.
pub fn flush_config_on_shutdown(
    paths: &AppPaths,
    config: &LauncherConfig,
    fallback: Option<&LauncherConfig>,
) -> Result<()> {
    let mut closed = CONFIG_WRITE
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    *closed = true;
    if let Some(fallback) = fallback
        && serde_json::to_vec(fallback)? == serde_json::to_vec(config)?
    {
        return Ok(());
    }
    write_config_bytes(&paths.config_file(), &serde_json::to_vec_pretty(config)?)
}
