use crate::core::config::detect_conflicting_jvm_args;
use crate::error::{LauncherError, Result};
use crate::platform::paths::AppPaths;
use serde::{Deserialize, Serialize};
use std::path::Path;
use uuid::Uuid;

const NATIVE_PRESET_DEFAULT: &str = include_str!("../../resources/presets/default.json");
const NATIVE_PRESET_LEGACY: &str = include_str!("../../resources/presets/legacy.json");
const NATIVE_PRESET_BALANCED: &str = include_str!("../../resources/presets/balanced.json");
const NATIVE_PRESET_PERFORMANCE: &str = include_str!("../../resources/presets/performance.json");

/// Preset de argumentos JVM (nativo ou personalizado pelo usuário).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JvmPreset {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_java: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_java: Option<u32>,
    #[serde(default)]
    pub jvm_args: String,
    #[serde(default)]
    pub builtin: bool,
}

impl JvmPreset {
    /// Verifica se o preset é compatível com a versão major do runtime Java selecionado.
    /// Quando a versão Java é desconhecida (`None`), retorna `true` para não bloquear indevidamente.
    pub fn is_compatible_with_java(&self, java_major: Option<u32>) -> bool {
        let Some(major) = java_major else {
            return true;
        };
        if let Some(min) = self.min_java
            && major < min
        {
            return false;
        }
        if let Some(max) = self.max_java
            && major > max
        {
            return false;
        }
        true
    }

    /// Formata a faixa de versões Java compatíveis para exibição na UI.
    pub fn java_range_label(&self) -> String {
        match (self.min_java, self.max_java) {
            (None, None) => "Any Java".to_string(),
            (Some(min), None) => format!("Java {min}+"),
            (None, Some(max)) => format!("Java ≤ {max}"),
            (Some(min), Some(max)) if min == max => format!("Java {min}"),
            (Some(min), Some(max)) => format!("Java {min}–{max}"),
        }
    }

    /// Valida nome, faixa de Java e ausência de argumentos de memória/PermGen gerenciados pelo launcher.
    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(LauncherError::Launch(
                "Preset name cannot be empty.".to_string(),
            ));
        }
        if let (Some(min), Some(max)) = (self.min_java, self.max_java)
            && min > max
        {
            return Err(LauncherError::Launch(
                "Minimum Java version cannot exceed maximum Java version.".to_string(),
            ));
        }
        let conflicts = detect_conflicting_jvm_args(&self.jvm_args);
        if !conflicts.is_empty() {
            return Err(LauncherError::Launch(format!(
                "Presets cannot contain launcher-managed memory/PermGen flags: {}",
                conflicts.join(", ")
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CustomPresetsFile {
    #[serde(default = "default_schema_version")]
    schema_version: u32,
    #[serde(default)]
    presets: Vec<JvmPreset>,
}

fn default_schema_version() -> u32 {
    1
}

/// Carrega os presets nativos embutidos a partir de `assets/presets/`.
pub fn builtin_presets() -> Vec<JvmPreset> {
    [
        NATIVE_PRESET_DEFAULT,
        NATIVE_PRESET_LEGACY,
        NATIVE_PRESET_BALANCED,
        NATIVE_PRESET_PERFORMANCE,
    ]
    .into_iter()
    .filter_map(|raw| {
        let mut p: JvmPreset = serde_json::from_str(raw).ok()?;
        p.builtin = true;
        Some(p)
    })
    .collect()
}

/// Gerenciador de presets nativos (somente leitura) + presets personalizados persistidos em `data_dir/presets/`.
#[derive(Debug, Clone)]
pub struct JvmPresetStore {
    native: Vec<JvmPreset>,
    custom: Vec<JvmPreset>,
}

impl Default for JvmPresetStore {
    fn default() -> Self {
        Self {
            native: builtin_presets(),
            custom: Vec::new(),
        }
    }
}

impl JvmPresetStore {
    /// Carrega presets nativos embutidos e presets personalizados do diretório de dados do usuário.
    pub fn load(paths: &AppPaths) -> Self {
        let native = builtin_presets();
        let file = paths.user_jvm_presets_file();
        let custom = Self::read_custom_file(&file).unwrap_or_default();
        Self { native, custom }
    }

    fn read_custom_file(path: &Path) -> Option<Vec<JvmPreset>> {
        let raw = std::fs::read_to_string(path).ok()?;
        let parsed: CustomPresetsFile = serde_json::from_str(&raw).ok()?;
        let native_ids: std::collections::HashSet<String> =
            builtin_presets().into_iter().map(|p| p.id).collect();
        let mut seen = std::collections::HashSet::new();
        let mut valid = Vec::new();
        for mut p in parsed.presets {
            p.builtin = false;
            if p.id.trim().is_empty() || native_ids.contains(&p.id) || !seen.insert(p.id.clone()) {
                continue;
            }
            if p.name.trim().is_empty() {
                continue;
            }
            valid.push(p);
        }
        Some(valid)
    }

    /// Salva apenas os presets personalizados no diretório de dados do usuário, de forma atômica.
    pub fn save_custom(&self, paths: &AppPaths) -> Result<()> {
        let path = paths.user_jvm_presets_file();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| LauncherError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let payload = CustomPresetsFile {
            schema_version: default_schema_version(),
            presets: self.custom.clone(),
        };
        let bytes =
            serde_json::to_vec_pretty(&payload).map_err(|source| LauncherError::JsonParse {
                path: path.clone(),
                source,
            })?;
        let parent = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| paths.data_dir.clone());
        let mut tmp =
            tempfile::NamedTempFile::new_in(&parent).map_err(|source| LauncherError::Io {
                path: parent.clone(),
                source,
            })?;
        std::io::Write::write_all(tmp.as_file_mut(), &bytes).map_err(|source| {
            LauncherError::Io {
                path: path.clone(),
                source,
            }
        })?;
        tmp.persist(&path).map_err(|err| LauncherError::Io {
            path,
            source: err.error,
        })?;
        Ok(())
    }

    /// Lista todos os presets (nativos primeiro, depois personalizados).
    pub fn all(&self) -> Vec<JvmPreset> {
        let mut out = Vec::with_capacity(self.native.len() + self.custom.len());
        out.extend(self.native.iter().cloned());
        out.extend(self.custom.iter().cloned());
        out
    }

    pub fn find_by_id(&self, id: &str) -> Option<&JvmPreset> {
        self.native
            .iter()
            .chain(self.custom.iter())
            .find(|p| p.id == id)
    }

    /// Cria um novo preset personalizado com identificador persistente único.
    pub fn create_custom(
        &mut self,
        name: String,
        description: Option<String>,
        min_java: Option<u32>,
        max_java: Option<u32>,
        jvm_args: String,
    ) -> Result<JvmPreset> {
        let preset = JvmPreset {
            id: format!("custom-{}", Uuid::new_v4().simple()),
            name: name.trim().to_string(),
            description: description
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty()),
            min_java,
            max_java,
            jvm_args: normalize_jvm_args(&jvm_args),
            builtin: false,
        };
        preset.validate()?;
        self.custom.push(preset.clone());
        Ok(preset)
    }

    /// Atualiza um preset personalizado preservando seu identificador persistente (`id`).
    pub fn update_custom(
        &mut self,
        id: &str,
        name: String,
        description: Option<String>,
        min_java: Option<u32>,
        max_java: Option<u32>,
        jvm_args: String,
    ) -> Result<JvmPreset> {
        if self.native.iter().any(|p| p.id == id) {
            return Err(LauncherError::Launch(
                "Native presets cannot be edited directly. Duplicate it to create a custom copy."
                    .to_string(),
            ));
        }
        let candidate = JvmPreset {
            id: id.to_string(),
            name: name.trim().to_string(),
            description: description
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty()),
            min_java,
            max_java,
            jvm_args: normalize_jvm_args(&jvm_args),
            builtin: false,
        };
        candidate.validate()?;
        let slot = self
            .custom
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| LauncherError::Launch("Preset not found.".to_string()))?;
        *slot = candidate.clone();
        Ok(candidate)
    }

    /// Renomeia um preset personalizado preservando seu `id`.
    pub fn rename_custom(&mut self, id: &str, new_name: String) -> Result<JvmPreset> {
        let current = self
            .custom
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| {
                if self.native.iter().any(|p| p.id == id) {
                    LauncherError::Launch("Native presets cannot be renamed.".to_string())
                } else {
                    LauncherError::Launch("Preset not found.".to_string())
                }
            })?;
        self.update_custom(
            id,
            new_name,
            current.description,
            current.min_java,
            current.max_java,
            current.jvm_args,
        )
    }

    /// Duplica qualquer preset (nativo ou personalizado) como um novo preset personalizado.
    pub fn duplicate(&mut self, id: &str) -> Result<JvmPreset> {
        let source = self
            .find_by_id(id)
            .cloned()
            .ok_or_else(|| LauncherError::Launch("Preset not found.".to_string()))?;
        let copy_name = format!("{} (Copy)", source.name);
        self.create_custom(
            copy_name,
            source.description,
            source.min_java,
            source.max_java,
            source.jvm_args,
        )
    }

    /// Exclui um preset personalizado. Presets nativos são protegidos.
    pub fn delete_custom(&mut self, id: &str) -> Result<bool> {
        if self.native.iter().any(|p| p.id == id) {
            return Err(LauncherError::Launch(
                "Native presets cannot be deleted.".to_string(),
            ));
        }
        let before = self.custom.len();
        self.custom.retain(|p| p.id != id);
        Ok(self.custom.len() < before)
    }

    /// Restaura os presets nativos do launcher para sua definição original.
    pub fn restore_native_presets(&mut self) {
        self.native = builtin_presets();
    }
}

/// Normaliza espaçamento de argumentos JVM preservando ordem e conteúdo.
pub fn normalize_jvm_args(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_presets_load_and_have_no_memory_conflicts() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), 4);
        for preset in &presets {
            assert!(preset.builtin);
            assert!(!preset.id.is_empty());
            assert!(
                preset.validate().is_ok(),
                "Native preset '{}' failed validation: {:?}",
                preset.name,
                preset.validate()
            );
        }
        assert!(presets.iter().any(|p| p.id == "builtin-default"));
        assert!(presets.iter().any(|p| p.id == "builtin-legacy"));
        assert!(presets.iter().any(|p| p.id == "builtin-balanced"));
        assert!(presets.iter().any(|p| p.id == "builtin-performance"));
    }

    #[test]
    fn java_compatibility_validation_works_accurately() {
        let presets = builtin_presets();
        let legacy = presets.iter().find(|p| p.id == "builtin-legacy").unwrap();
        let balanced = presets.iter().find(|p| p.id == "builtin-balanced").unwrap();
        let default = presets.iter().find(|p| p.id == "builtin-default").unwrap();

        assert!(legacy.is_compatible_with_java(Some(7)));
        assert!(legacy.is_compatible_with_java(Some(8)));
        assert!(!legacy.is_compatible_with_java(Some(17)));
        assert!(!legacy.is_compatible_with_java(Some(21)));

        assert!(!balanced.is_compatible_with_java(Some(8)));
        assert!(balanced.is_compatible_with_java(Some(17)));
        assert!(balanced.is_compatible_with_java(Some(21)));

        assert!(default.is_compatible_with_java(Some(7)));
        assert!(default.is_compatible_with_java(Some(21)));
    }

    #[test]
    fn custom_presets_persist_rename_duplicate_delete_and_reject_memory_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let mut store = JvmPresetStore::load(&paths);

        // Memory/PermGen flags must be rejected
        assert!(
            store
                .create_custom(
                    "Bad".into(),
                    None,
                    Some(17),
                    None,
                    "-Xmx4G -XX:+UseG1GC".into()
                )
                .is_err()
        );
        assert!(
            store
                .create_custom(
                    "Bad PermGen".into(),
                    None,
                    Some(7),
                    Some(7),
                    "-XX:MaxPermSize=256M".into()
                )
                .is_err()
        );

        // Create & persist
        let created = store
            .create_custom(
                "My ZGC".into(),
                Some("Generational ZGC".into()),
                Some(21),
                None,
                "-XX:+UseZGC -XX:+ZGenerational".into(),
            )
            .unwrap();
        let original_id = created.id.clone();

        // Rename preserves persistent ID
        let renamed = store
            .rename_custom(&original_id, "My ZGC Renamed".into())
            .unwrap();
        assert_eq!(renamed.id, original_id);
        assert_eq!(renamed.name, "My ZGC Renamed");

        // Duplicate native preset
        let dup = store.duplicate("builtin-balanced").unwrap();
        assert!(!dup.builtin);
        assert_ne!(dup.id, "builtin-balanced");

        store.save_custom(&paths).unwrap();

        // Reload from disk
        let reloaded = JvmPresetStore::load(&paths);
        assert_eq!(reloaded.all().len(), 6);
        assert_eq!(
            reloaded.find_by_id(&original_id).unwrap().name,
            "My ZGC Renamed"
        );

        // Native deletion blocked; custom deletion succeeds
        let mut store2 = reloaded;
        assert!(store2.delete_custom("builtin-default").is_err());
        assert!(store2.delete_custom(&original_id).unwrap());
        assert!(store2.find_by_id(&original_id).is_none());
    }
}
