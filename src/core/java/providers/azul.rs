use crate::core::java::providers::{AvailableJavaBuild, JavaPackageType, JavaProviderKind};
use crate::error::{LauncherError, Result};
use reqwest::Client;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct AzulPackage {
    java_version: Vec<u32>,
    #[serde(default)]
    distro_version: Vec<u32>,
    name: String,
    download_url: String,
}

fn azul_os_and_ext() -> Result<(&'static str, &'static str)> {
    match std::env::consts::OS {
        "linux" => Ok(("linux", "tar.gz")),
        "macos" => Ok(("macos", "tar.gz")),
        "windows" => Ok(("windows", "zip")),
        other => Err(LauncherError::JavaRuntime(format!(
            "Unsupported OS for Azul Zulu: {other}"
        ))),
    }
}

fn azul_arch() -> Result<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Ok("x64"),
        "aarch64" => Ok("arm64"),
        "x86" => Ok("x86"),
        other => Err(LauncherError::JavaRuntime(format!(
            "Unsupported arch for Azul Zulu: {other}"
        ))),
    }
}

/// Consulta a API oficial de metadados do Azul Zulu.
pub async fn fetch_azul_builds(client: &Client) -> Result<Vec<AvailableJavaBuild>> {
    let (os, ext) = azul_os_and_ext()?;
    let arch = azul_arch()?;
    let fetch = |kind| async move {
        client
            .get("https://api.azul.com/metadata/v1/zulu/packages/")
            .query(&[
                ("os", os),
                ("arch", arch),
                ("archive_type", ext),
                ("java_package_type", kind),
                ("javafx_bundled", "false"),
                ("crac_supported", "false"),
                ("latest", "true"),
                ("release_status", "ga"),
                ("page_size", "100"),
            ])
            .send()
            .await?
            .error_for_status()?
            .json::<Vec<AzulPackage>>()
            .await
    };
    // A API filtra por tipo, mas não inclui esse campo nos resultados.
    let (jres, jdks) = tokio::try_join!(fetch("jre"), fetch("jdk"))?;
    let packages = jres
        .into_iter()
        .map(|pkg| (pkg, JavaPackageType::Jre))
        .chain(jdks.into_iter().map(|pkg| (pkg, JavaPackageType::Jdk)));

    let mut builds = Vec::new();
    for (pkg, pkg_type) in packages {
        let Some(&major) = pkg.java_version.first() else {
            continue;
        };
        if major < 8 {
            continue;
        }
        if os == "linux" && pkg.name.contains("linux_musl") != cfg!(target_env = "musl") {
            continue;
        }
        let full_version = pkg
            .java_version
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(".");
        let build_number = if !pkg.distro_version.is_empty() {
            Some(
                pkg.distro_version
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("."),
            )
        } else {
            None
        };

        builds.push(AvailableJavaBuild {
            provider: JavaProviderKind::Azul,
            distribution: "Azul Zulu".to_string(),
            component: None,
            major_version: major,
            full_version,
            build_number,
            release_date: None,
            arch: arch.to_string(),
            os: os.to_string(),
            package_type: pkg_type,
            jvm_impl: Some("hotspot".to_string()),
            download_url: pkg.download_url,
            download_size: None,
            checksum: None,
            is_recommended: matches!(major, 8 | 17 | 21) && pkg_type == JavaPackageType::Jre,
            is_experimental: false,
        });
    }

    builds.sort_by_key(|a| std::cmp::Reverse(a.major_version));
    Ok(builds)
}
