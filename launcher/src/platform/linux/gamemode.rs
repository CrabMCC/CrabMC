use crate::core::tweaks::model::ToolAvailability;
use std::path::PathBuf;
use std::process::Command;

/// Procura um executável no `PATH` atual sem recorrer a shell.
pub fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Interpreta a saída de `gamemoded -s` (consulta rápida de status, ~5ms)
/// sem executar `gamemoded -t` (que dorme >5s testando o reaper thread).
fn classify_gamemode_status(success: bool, stdout: &str, stderr: &str) -> ToolAvailability {
    if success {
        return ToolAvailability::Available;
    }
    let combined = format!("{stdout} {stderr}").trim().to_string();
    let lower = combined.to_ascii_lowercase();
    if lower.contains("gamemode is active") || lower.contains("gamemode is inactive") {
        return ToolAvailability::Available;
    }
    let reason = if combined.is_empty() {
        "GameMode daemon status check failed".to_string()
    } else {
        combined
            .lines()
            .last()
            .unwrap_or("GameMode unavailable")
            .to_string()
    };
    ToolAvailability::Unavailable(reason)
}

/// Detecta disponibilidade do `gamemoderun` e do daemon Feral GameMode no Linux.
/// Não instala pacotes, não usa sudo e não altera configurações globais do sistema.
pub fn detect_gamemode() -> (ToolAvailability, Option<PathBuf>) {
    let Some(exec) = find_in_path("gamemoderun") else {
        return (ToolAvailability::NotInstalled, None);
    };

    // Usa `gamemoded -s` (status instantâneo) em vez de `gamemoded -t` (autoteste de ~6.4s).
    if let Some(daemon) = find_in_path("gamemoded") {
        if let Ok(out) = Command::new(&daemon).arg("-s").output() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            return (
                classify_gamemode_status(out.status.success(), &stdout, &stderr),
                Some(exec),
            );
        }
    }

    // Caso apenas `gamemoderun` exista (ex.: wrapper de sistema/Flatpak), marca como disponível.
    (ToolAvailability::Available, Some(exec))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamemode_status_accepts_inactive_and_active_without_selftest_delay() {
        assert_eq!(
            classify_gamemode_status(true, "gamemode is inactive\n", ""),
            ToolAvailability::Available
        );
        assert_eq!(
            classify_gamemode_status(true, "gamemode is active\n", ""),
            ToolAvailability::Available
        );
        assert_eq!(
            classify_gamemode_status(false, "gamemode is inactive\n", ""),
            ToolAvailability::Available
        );
        assert!(matches!(
            classify_gamemode_status(false, "", "D-Bus error"),
            ToolAvailability::Unavailable(_)
        ));
    }
}
