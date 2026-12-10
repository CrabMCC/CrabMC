use crate::platform::paths::AppPaths;
use std::path::{Path, PathBuf};

const AGENT_JAR_NAME: &str = "crab-legacy-fix.jar";

include!(concat!(env!("OUT_DIR"), "/legacy_fix_agent.rs"));

/// Returns `true` for legacy Minecraft versions (Alpha, Beta, and Releases up to 1.7.5)
/// that rely on discontinued Mojang / Amazon S3 skin and cape endpoints.
/// Modern versions (1.7.6+) use Mojang's UUID sessionserver and are never intercepted.
pub fn is_legacy_online_fix_version(version_id: &str, version_type: &str) -> bool {
    if matches!(version_type, "old_alpha" | "old_beta") {
        return true;
    }
    let lower = version_id.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.starts_with('a')
        || lower.starts_with("alpha")
        || lower.starts_with('b')
        || lower.starts_with("beta")
        || lower.starts_with("inf-")
        || lower.starts_with("in-")
        || lower.starts_with("c0.")
        || lower.starts_with("rd-")
    {
        return true;
    }

    let nums: Vec<u32> = lower
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u32>().ok())
        .collect();
    if nums.len() >= 2 && nums[0] == 1 {
        let minor = nums[1];
        let patch = nums.get(2).copied().unwrap_or(0);
        return minor < 7 || (minor == 7 && patch <= 5);
    }
    false
}

/// Resolves the path to `crab-legacy-fix.jar` from installed package locations,
/// user data directory, or development workspace build output.
pub fn resolve_legacy_fix_jar(paths: &AppPaths) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for candidate in [
            exe_dir.join(AGENT_JAR_NAME),
            exe_dir.join("lib").join(AGENT_JAR_NAME),
            exe_dir.join("../share/crabmc").join(AGENT_JAR_NAME),
            exe_dir.join("../share/crab-launcher").join(AGENT_JAR_NAME),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // Development fallbacks inside repository checkout
    for dev_candidate in [
        Path::new("app")
            .join("resources")
            .join("legacy-fix")
            .join(AGENT_JAR_NAME),
        Path::new("resources")
            .join("legacy-fix")
            .join(AGENT_JAR_NAME),
        Path::new("app")
            .join("patches")
            .join("legacy-fix")
            .join("build")
            .join("libs")
            .join(AGENT_JAR_NAME),
        Path::new("patches")
            .join("legacy-fix")
            .join("build")
            .join("libs")
            .join(AGENT_JAR_NAME),
    ] {
        if dev_candidate.is_file() {
            return dev_candidate.canonicalize().ok().or(Some(dev_candidate));
        }
    }

    let data_candidate = paths.data_dir.join("agents").join(AGENT_JAR_NAME);
    if let Some(bytes) = BUNDLED_LEGACY_FIX_JAR {
        let needs_write = std::fs::metadata(&data_candidate)
            .map(|m| m.len() != bytes.len() as u64)
            .unwrap_or(true);
        if needs_write {
            if let Some(parent) = data_candidate.parent() {
                let _ = std::fs::create_dir_all(parent);
                if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent)
                    && std::io::Write::write_all(&mut tmp, bytes).is_ok()
                    && tmp.persist(&data_candidate).is_ok()
                {
                    return Some(data_candidate);
                }
            }
        } else {
            return Some(data_candidate);
        }
    }

    if data_candidate.is_file() {
        return Some(data_candidate);
    }

    None
}

/// Builds the `-D` properties and `-javaagent` JVM arguments for Crab Legacy Fix.
pub fn build_legacy_fix_jvm_args(
    jar_path: &Path,
    version_id: &str,
    player_username: &str,
    paths: &AppPaths,
) -> Vec<String> {
    let cache_dir = paths.cache_dir.join("legacy-fix");
    let _ = std::fs::create_dir_all(&cache_dir);
    let mut args = vec![
        format!("-Dcrab.legacyfix.version={version_id}"),
        format!("-Dcrab.legacyfix.cacheDir={}", cache_dir.to_string_lossy()),
    ];
    let trimmed_user = player_username.trim();
    if !trimmed_user.is_empty() {
        args.push(format!("-Dcrab.legacyfix.username={trimmed_user}"));
    }
    args.push(format!("-javaagent:{}", jar_path.to_string_lossy()));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_legacy_vs_modern_versions() {
        assert!(is_legacy_online_fix_version("a1.2.6", "old_alpha"));
        assert!(is_legacy_online_fix_version("b1.7.3", "old_beta"));
        assert!(is_legacy_online_fix_version("1.2.5", "release"));
        assert!(is_legacy_online_fix_version("1.5.2", "release"));
        assert!(is_legacy_online_fix_version("1.6.4", "release"));
        assert!(is_legacy_online_fix_version("1.7.5", "release"));

        assert!(!is_legacy_online_fix_version("1.7.6", "release"));
        assert!(!is_legacy_online_fix_version("1.7.10", "release"));
        assert!(!is_legacy_online_fix_version("1.8.9", "release"));
        assert!(!is_legacy_online_fix_version("1.21.4", "release"));
    }

    #[test]
    fn resolves_and_materializes_bundled_legacy_fix_jar() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let resolved = resolve_legacy_fix_jar(&paths);
        assert!(
            resolved.as_ref().is_some_and(|p| p.is_file()),
            "Expected resolve_legacy_fix_jar to locate or materialize crab-legacy-fix.jar"
        );
    }
}
