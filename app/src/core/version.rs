use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;
use std::sync::OnceLock;

/// First calendar year (2026 -> `26`) where CrabMC adopted CalVer (`YY.MM` / `YY.MM_NN`).
const CALVER_START_YEAR: u64 = 26;

/// Parsed CrabMC launcher version supporting both CalVer (`26.12`, `26.12_01`, `27.01`, `27.01_02`),
/// Cargo SemVer equivalents (`26.12.0`, `26.12.1`, `27.1.0`), and legacy SemVer (`0.1.11`) strings.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LauncherVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl LauncherVersion {
    /// Parses a CalVer or SemVer launcher version string (with optional leading `v`/`V`,
    /// optional `_NN` corrective patch suffix, optional `-prerelease`, and optional `+build` metadata).
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        if without_v.is_empty() {
            return None;
        }

        // Strip build metadata (+...) before splitting pre-release (-...).
        let without_build = without_v
            .split_once('+')
            .map_or(without_v, |(core, _)| core);
        let (core, pre) = match without_build.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some(_) => return None,
            None => (without_build, None),
        };

        // Support both `YY.MM_NN` (public CalVer corrective release) and `MAJOR.MINOR[.PATCH]`.
        let (major, minor, patch) = if let Some((ym, patch_str)) = core.split_once('_') {
            if patch_str.is_empty() || !patch_str.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let parts: Vec<&str> = ym.split('.').collect();
            if parts.len() != 2
                || parts
                    .iter()
                    .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            let major: u64 = parts[0].parse().ok()?;
            let minor: u64 = parts[1].parse().ok()?;
            let patch: u64 = patch_str.parse().ok()?;
            if major < CALVER_START_YEAR || patch == 0 {
                return None;
            }
            (major, minor, patch)
        } else {
            let parts: Vec<&str> = core.split('.').collect();
            if parts.len() != 2 && parts.len() != 3 {
                return None;
            }
            if parts
                .iter()
                .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            let major: u64 = parts[0].parse().ok()?;
            let minor: u64 = parts[1].parse().ok()?;
            let patch: u64 = if parts.len() == 3 {
                parts[2].parse().ok()?
            } else {
                0
            };
            (major, minor, patch)
        };

        if major >= CALVER_START_YEAR && minor == 0 {
            return None;
        }

        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// Returns true if this version uses the CalVer scheme (`26.12+`).
    pub fn is_calver(&self) -> bool {
        self.major >= CALVER_START_YEAR
    }

    /// Formats the version as a SemVer-compatible 3-part string with normalized
    /// (non-zero-padded) numeric components, e.g. `27.01` -> `"27.1.0"`.
    pub fn to_semver_string(&self) -> String {
        match &self.pre {
            Some(pre) => format!("{}.{}.{}-{pre}", self.major, self.minor, self.patch),
            None => format!("{}.{}.{}", self.major, self.minor, self.patch),
        }
    }

    /// Formats the version as a Windows 4-part numeric file/product version, e.g. `"27.1.0.0"`.
    pub fn to_windows_quad(&self) -> String {
        format!("{}.{}.{}.0", self.major, self.minor, self.patch)
    }

    /// Formats the canonical Git tag name with the `v` prefix, e.g. `"v26.12"` or `"v26.12_01"`.
    pub fn tag_name(&self) -> String {
        format!("v{self}")
    }
}

impl fmt::Display for LauncherVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_calver() {
            if self.patch == 0 {
                write!(f, "{}.{:02}", self.major, self.minor)?;
            } else {
                write!(f, "{}.{:02}_{:02}", self.major, self.minor, self.patch)?;
            }
        } else {
            write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        }
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

impl Ord for LauncherVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for LauncherVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns the parsed current CrabMC launcher version from `CARGO_PKG_VERSION`.
pub fn current_launcher_version() -> LauncherVersion {
    LauncherVersion::parse(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be a valid CrabMC version")
}

/// Returns the canonical public-facing version string (e.g. `"26.12"`, `"26.12.1"`, `"27.01"`).
pub fn display_launcher_version() -> &'static str {
    static DISPLAY: OnceLock<String> = OnceLock::new();
    DISPLAY
        .get_or_init(|| current_launcher_version().to_string())
        .as_str()
}

/// Tipo de versão do Minecraft no manifesto oficial.
/// Mantém variantes futuras (old_beta, old_alpha) para evolução sem quebra de compatibilidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionType {
    Release,
    Snapshot,
    OldBeta,
    OldAlpha,
    #[serde(other)]
    Unknown,
}

impl VersionType {
    /// Indica se o tipo é suportado na interface nesta fase.
    pub fn is_supported_phase1(self) -> bool {
        matches!(self, Self::Release | Self::Snapshot)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Release => "Release",
            Self::Snapshot => "Snapshot",
            Self::OldBeta => "Beta",
            Self::OldAlpha => "Alpha",
            Self::Unknown => "Unknown",
        }
    }
}

impl fmt::Display for VersionType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Entrada resumida de uma versão do Minecraft pronta para exibição e filtragem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinecraftVersion {
    pub id: String,
    pub version_type: VersionType,
    pub release_time: DateTime<Utc>,
    pub url: String,
}

impl MinecraftVersion {
    /// Data de lançamento formatada de forma compacta (YYYY-MM-DD).
    pub fn formatted_release_date(&self) -> String {
        self.release_time.format("%Y-%m-%d").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calver_parsing_formatting_and_normalization() {
        let v26_12 = LauncherVersion::parse("26.12.0").expect("parse 26.12.0");
        assert_eq!(v26_12.to_string(), "26.12");
        assert_eq!(v26_12.tag_name(), "v26.12");
        assert_eq!(v26_12.to_semver_string(), "26.12.0");
        assert_eq!(v26_12.to_windows_quad(), "26.12.0.0");

        let v26_12_tag = LauncherVersion::parse("v26.12").expect("parse v26.12");
        assert_eq!(v26_12_tag, v26_12);

        let v26_12_1 = LauncherVersion::parse("v26.12_01").expect("parse v26.12_01");
        assert_eq!(v26_12_1.to_string(), "26.12_01");
        assert_eq!(v26_12_1.tag_name(), "v26.12_01");
        assert_eq!(v26_12_1.to_semver_string(), "26.12.1");
        assert_eq!(v26_12_1.to_windows_quad(), "26.12.1.0");
        assert_eq!(LauncherVersion::parse("26.12.1"), Some(v26_12_1.clone()));

        let v27_01 = LauncherVersion::parse("v27.01").expect("parse v27.01");
        assert_eq!(v27_01.to_string(), "27.01");
        assert_eq!(v27_01.tag_name(), "v27.01");
        assert_eq!(v27_01.to_semver_string(), "27.1.0");
        assert_eq!(v27_01.to_windows_quad(), "27.1.0.0");
        assert_eq!(LauncherVersion::parse("27.1.0"), Some(v27_01.clone()));

        let v27_01_2 = LauncherVersion::parse("27.1.2").expect("parse 27.1.2");
        assert_eq!(v27_01_2.to_string(), "27.01_02");
        assert_eq!(v27_01_2.tag_name(), "v27.01_02");
        assert_eq!(v27_01_2.to_semver_string(), "27.1.2");
        assert_eq!(LauncherVersion::parse("v27.01_02"), Some(v27_01_2));

        let v26_12_stable = LauncherVersion::parse("v26.12+stable").expect("parse +stable");
        assert_eq!(v26_12_stable, v26_12);

        let legacy = LauncherVersion::parse("v0.1.11").expect("parse legacy 0.1.11");
        assert!(!legacy.is_calver());
        assert_eq!(legacy.to_string(), "0.1.11");

        let v26_13 = LauncherVersion::parse("v26.13").expect("parse v26.13");
        assert_eq!(v26_13.to_string(), "26.13");
        assert_eq!(v26_13.tag_name(), "v26.13");
        assert_eq!(v26_13.to_semver_string(), "26.13.0");
        assert_eq!(v26_13.to_windows_quad(), "26.13.0.0");

        assert!(LauncherVersion::parse("26.00").is_none());
        assert!(LauncherVersion::parse("26.12_00").is_none());
        assert!(LauncherVersion::parse("not-a-version").is_none());
    }

    #[test]
    fn calver_and_legacy_semver_ordering() {
        let ordered = [
            "0.1.10",
            "0.1.11",
            "26.12-rc.1",
            "26.12",
            "26.12_01",
            "26.12_02",
            "26.13",
            "27.01",
            "27.01_01",
            "27.02",
        ];
        let parsed: Vec<LauncherVersion> = ordered
            .iter()
            .map(|s| LauncherVersion::parse(s).expect("valid version"))
            .collect();
        for pair in parsed.windows(2) {
            assert!(pair[0] < pair[1], "expected {} < {}", pair[0], pair[1]);
        }
    }
}
