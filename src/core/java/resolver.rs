use crate::core::components::model::ModloaderKind;
use crate::core::java::runtime::JavaRuntime;
use crate::core::minecraft::metadata::VersionMetadata;

/// Determina a major version do Java exigida por uma versão do Minecraft.
/// Fonte primária: campo oficial `javaVersion.majorVersion` nos metadados da Mojang.
/// Fallback documentado: Java 8 para versões legadas sem o campo `javaVersion` (anteriores a 1.17).
pub fn required_java_major(metadata: &VersionMetadata) -> u32 {
    if let Some(req) = &metadata.java_version {
        return req.major_version;
    }
    // Versões anteriores à 1.17 não incluíam o campo `javaVersion` e exigiam Java 8.
    8
}

/// Seleciona o runtime Java mais adequado para a major version exigida.
/// Prioriza correspondência exata; caso não exista e seja Java >= 17, aceita uma versão mais recente compatível.
pub fn select_compatible_runtime(
    runtimes: &[JavaRuntime],
    required_major: u32,
) -> Option<&JavaRuntime> {
    // 1. Correspondência exata (preferindo runtimes gerenciados pelo Crab em caso de empate)
    if let Some(exact) = runtimes
        .iter()
        .find(|rt| rt.major_version == required_major)
    {
        return Some(exact);
    }

    // 2. Para versões modernas (Java 17+), aceita o menor runtime mais novo disponível.
    if required_major >= 17 {
        return runtimes
            .iter()
            .filter(|rt| rt.major_version > required_major)
            .min_by_key(|rt| rt.major_version);
    }

    None
}

/// Resultado da verificação real de compatibilidade entre Java, Minecraft e Modloader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JavaCompatibilityStatus {
    Compatible,
    Incompatible {
        required_major: u32,
        recommended_label: String,
        reason: String,
    },
    Unknown {
        required_major: u32,
        recommended_label: String,
        reason: String,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct JavaMajorRange {
    min: u32,
    max: Option<u32>,
}

impl JavaMajorRange {
    pub fn for_instance(metadata_major: u32, loader: Option<ModloaderKind>) -> Self {
        let min = metadata_major.max(if loader == Some(ModloaderKind::NeoForge) {
            17
        } else {
            8
        });
        let max = if metadata_major <= 8 {
            Some(min)
        } else if min <= 17 && loader == Some(ModloaderKind::Forge) {
            Some(21)
        } else {
            None
        };
        Self { min, max }
    }

    pub fn contains(self, major: u32) -> bool {
        major >= self.min && self.max.is_none_or(|max| major <= max)
    }

    pub fn minimum(self) -> u32 {
        self.min
    }
}

/// Avalia a compatibilidade de um runtime Java considerando os metadados do Minecraft,
/// requisitos de versões antigas e restrições conhecidas dos modloaders.
pub fn evaluate_java_compatibility(
    mc_version: &str,
    metadata_required_major: u32,
    modloader_kind: Option<ModloaderKind>,
    probed: Option<&JavaRuntime>,
) -> JavaCompatibilityStatus {
    let range = JavaMajorRange::for_instance(metadata_required_major, modloader_kind);
    let min_major = range.min;
    let exact_only = range.max == Some(min_major);

    let recommended_label = if exact_only {
        format!("Java {min_major}")
    } else {
        format!("Java {min_major}+")
    };

    let Some(rt) = probed else {
        return JavaCompatibilityStatus::Unknown {
            required_major: min_major,
            recommended_label,
            reason: "Could not reliably detect the version of the selected Java executable. Verify the path or select a known runtime.".to_string(),
        };
    };

    if rt.major_version == 0 {
        return JavaCompatibilityStatus::Unknown {
            required_major: min_major,
            recommended_label,
            reason: format!(
                "Unable to determine the Java version from '{}'.",
                rt.path.display()
            ),
        };
    }

    if range.contains(rt.major_version) {
        return JavaCompatibilityStatus::Compatible;
    }
    if exact_only {
        return JavaCompatibilityStatus::Incompatible {
            required_major: min_major,
            recommended_label,
            reason: format!(
                "Minecraft {mc_version} requires Java {min_major} (legacy runtime/classloader compatibility), but the selected runtime is Java {}.",
                rt.major_version
            ),
        };
    }

    if rt.major_version < min_major {
        return JavaCompatibilityStatus::Incompatible {
            required_major: min_major,
            recommended_label,
            reason: format!(
                "Minecraft {mc_version} requires at least Java {min_major}, but the selected runtime is Java {}.",
                rt.major_version
            ),
        };
    }

    JavaCompatibilityStatus::Incompatible {
        required_major: min_major,
        recommended_label: format!("Java {min_major}"),
        reason: format!(
            "Forge for Minecraft {mc_version} targets Java {min_major} and may fail to boot on Java {}.",
            rt.major_version
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_range_respects_legacy_and_loader_constraints() {
        let legacy = JavaMajorRange::for_instance(8, None);
        assert!(legacy.contains(8));
        assert!(!legacy.contains(17));

        let forge = JavaMajorRange::for_instance(17, Some(ModloaderKind::Forge));
        assert!(!forge.contains(16));
        assert!(forge.contains(17));
        assert!(forge.contains(21));
        assert!(!forge.contains(22));

        let modern = JavaMajorRange::for_instance(21, Some(ModloaderKind::Fabric));
        assert!(!modern.contains(17));
        assert!(modern.contains(21));
        assert!(modern.contains(25));
    }
}
