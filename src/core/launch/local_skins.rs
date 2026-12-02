use crate::core::auth::account::{AccountKind, AccountsFile};
use crate::platform::paths::AppPaths;
use serde::Deserialize;
use std::path::{Path, PathBuf};

const AGENT_JAR_NAME: &str = "crab-local-skins.jar";

include!(concat!(env!("OUT_DIR"), "/local_skins_agent.rs"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLocalTextures {
    pub skin_path: PathBuf,
    pub variant: String,
    pub cape_path: Option<PathBuf>,
}

#[derive(Deserialize)]
struct SkinIndexMinimal {
    #[serde(default)]
    skins: Vec<SkinEntryMinimal>,
}

#[derive(Deserialize)]
struct SkinEntryMinimal {
    id: String,
    file_name: String,
}

#[derive(Deserialize)]
struct CapeIndexMinimal {
    #[serde(default)]
    capes: Vec<CapeEntryMinimal>,
}

#[derive(Deserialize)]
struct CapeEntryMinimal {
    id: String,
    file_name: String,
}

/// Resolves the path to `crab-local-skins.jar` from installed package locations,
/// repository assets, or materializes the bundled agent JAR into `paths.data_dir/agents/`.
pub fn resolve_local_skins_jar(paths: &AppPaths) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for candidate in [
                exe_dir.join(AGENT_JAR_NAME),
                exe_dir.join("lib").join(AGENT_JAR_NAME),
                exe_dir.join("../share/crab-launcher").join(AGENT_JAR_NAME),
            ] {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    for dev_candidate in [
        Path::new("assets")
            .join("tweaks")
            .join("local-skins")
            .join(AGENT_JAR_NAME),
        Path::new("tweaks")
            .join("local-skins")
            .join("build")
            .join("libs")
            .join(AGENT_JAR_NAME),
    ] {
        if dev_candidate.is_file() {
            return dev_candidate.canonicalize().ok().or(Some(dev_candidate));
        }
    }

    let data_candidate = paths.data_dir.join("agents").join(AGENT_JAR_NAME);
    if let Some(bytes) = BUNDLED_LOCAL_SKINS_JAR {
        let needs_write = std::fs::metadata(&data_candidate)
            .map(|m| m.len() != bytes.len() as u64)
            .unwrap_or(true);
        if needs_write {
            if let Some(parent) = data_candidate.parent() {
                let _ = std::fs::create_dir_all(parent);
                if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent) {
                    if std::io::Write::write_all(&mut tmp, bytes).is_ok()
                        && tmp.persist(&data_candidate).is_ok()
                    {
                        return Some(data_candidate);
                    }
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

/// Looks up the offline account's configured local skin and optional cape files on disk.
/// Returns `None` if the account is not offline or has no custom local skin configured.
pub fn resolve_offline_textures_for_launch(
    paths: &AppPaths,
    uuid: &str,
    username: &str,
) -> Option<ResolvedLocalTextures> {
    let raw = std::fs::read(paths.accounts_file()).ok()?;
    let accounts_file: AccountsFile = serde_json::from_slice(&raw).ok()?;
    let account = accounts_file.accounts.into_iter().find(|a| {
        a.kind == AccountKind::Offline
            && (a.uuid.eq_ignore_ascii_case(uuid) || a.username.eq_ignore_ascii_case(username))
    })?;

    let skin_id = account.local_skin_id.as_deref().filter(|s| !s.is_empty())?;
    let skins_dir = paths.skins_dir();
    let skin_index_raw = std::fs::read(skins_dir.join("library.json")).ok()?;
    let skin_index: SkinIndexMinimal = serde_json::from_slice(&skin_index_raw).ok()?;
    let skin_entry = skin_index.skins.into_iter().find(|s| s.id == skin_id)?;
    let skin_path = skins_dir.join(&skin_entry.file_name);
    if !skin_path.is_file() {
        return None;
    }

    let variant = account
        .local_skin_variant
        .as_deref()
        .filter(|v| v.eq_ignore_ascii_case("slim"))
        .map(|_| "slim".to_string())
        .unwrap_or_else(|| "classic".to_string());

    let cape_path = account
        .local_cape_id
        .as_deref()
        .filter(|c| !c.is_empty())
        .and_then(|cape_id| {
            let capes_dir = paths.data_dir.join("capes");
            let raw_capes = std::fs::read(capes_dir.join("library.json")).ok()?;
            let cape_index: CapeIndexMinimal = serde_json::from_slice(&raw_capes).ok()?;
            let cape_entry = cape_index.capes.into_iter().find(|c| c.id == cape_id)?;
            let path = capes_dir.join(&cape_entry.file_name);
            path.is_file().then_some(path)
        });

    Some(ResolvedLocalTextures {
        skin_path,
        variant,
        cape_path,
    })
}

/// Builds the `-D` properties and `-javaagent` JVM arguments for Crab Local Skins.
pub fn build_local_skins_jvm_args(
    jar_path: &Path,
    version_id: &str,
    username: &str,
    uuid: &str,
    textures: &ResolvedLocalTextures,
) -> Vec<String> {
    let mut args = vec![
        format!("-Dcrab.localskins.version={version_id}"),
        format!("-Dcrab.localskins.username={username}"),
        format!("-Dcrab.localskins.uuid={uuid}"),
        format!(
            "-Dcrab.localskins.skinPath={}",
            textures.skin_path.to_string_lossy()
        ),
        format!("-Dcrab.localskins.variant={}", textures.variant),
    ];
    if let Some(ref cape) = textures.cape_path {
        args.push(format!(
            "-Dcrab.localskins.capePath={}",
            cape.to_string_lossy()
        ));
    }
    args.push(format!("-javaagent:{}", jar_path.to_string_lossy()));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_and_materializes_bundled_local_skins_jar() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let resolved = resolve_local_skins_jar(&paths);
        assert!(
            resolved.as_ref().is_some_and(|p| p.is_file()),
            "Expected resolve_local_skins_jar to locate or materialize crab-local-skins.jar"
        );
    }

    #[test]
    fn builds_expected_local_skins_jvm_args() {
        let textures = ResolvedLocalTextures {
            skin_path: PathBuf::from("/tmp/my-skin.png"),
            variant: "slim".to_string(),
            cape_path: Some(PathBuf::from("/tmp/my-cape.png")),
        };
        let args = build_local_skins_jvm_args(
            Path::new("/tmp/crab-local-skins.jar"),
            "1.21.4",
            "OfflinePlayer",
            "00112233445566778899aabbccddeeff",
            &textures,
        );
        assert!(args.iter().any(|a| a == "-Dcrab.localskins.variant=slim"));
        assert!(args
            .iter()
            .any(|a| a == "-Dcrab.localskins.skinPath=/tmp/my-skin.png"));
        assert!(args
            .iter()
            .any(|a| a == "-Dcrab.localskins.capePath=/tmp/my-cape.png"));
        assert!(args
            .iter()
            .any(|a| a == "-javaagent:/tmp/crab-local-skins.jar"));
    }
}
