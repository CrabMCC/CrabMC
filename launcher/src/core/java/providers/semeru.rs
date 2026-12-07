use crate::core::java::providers::adoptium::{adoptium_arch, adoptium_os};
use crate::core::java::providers::{AvailableJavaBuild, JavaPackageType, JavaProviderKind};
use crate::error::{LauncherError, Result};
use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use serde::Deserialize;

#[derive(Deserialize)]
struct SemeruRelease {
    tag_name: String,
    published_at: Option<String>,
    assets: Vec<SemeruAsset>,
}

#[derive(Deserialize)]
struct SemeruAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

/// Consulta os releases oficiais mantidos pela IBM.
pub async fn fetch_semeru_builds(client: &Client) -> Result<Vec<AvailableJavaBuild>> {
    let os = adoptium_os()?;
    let arch = adoptium_arch()?;
    let extension = if os == "windows" { ".zip" } else { ".tar.gz" };
    let mut releases = stream::iter([25, 21, 17, 11, 8])
        .map(|major| async move {
            let url = format!(
                "https://api.github.com/repos/ibmruntimes/semeru{major}-binaries/releases/latest"
            );
            let release = client
                .get(url)
                .send()
                .await?
                .error_for_status()?
                .json::<SemeruRelease>()
                .await?;
            Ok::<_, reqwest::Error>((major, release))
        })
        .buffer_unordered(4);

    let mut builds = Vec::new();
    let mut first_error = None;
    while let Some(result) = releases.next().await {
        let (major, release) = match result {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!("Could not load IBM Semeru release: {error}");
                first_error.get_or_insert(error);
                continue;
            }
        };
        let Some(version) = release.tag_name.strip_prefix("jdk-") else {
            continue;
        };
        let released = release
            .published_at
            .as_deref()
            .and_then(|date| date.get(..10))
            .map(str::to_owned);

        for (kind, package_type) in [("jre", JavaPackageType::Jre), ("jdk", JavaPackageType::Jdk)] {
            let name = format!("ibm-semeru-open-{kind}_{arch}_{os}_{version}{extension}");
            let Some(asset) = release.assets.iter().find(|asset| asset.name == name) else {
                continue;
            };
            builds.push(AvailableJavaBuild {
                provider: JavaProviderKind::Semeru,
                distribution: "IBM Semeru Open".into(),
                component: None,
                major_version: major,
                full_version: version.into(),
                build_number: None,
                release_date: released.clone(),
                arch: arch.into(),
                os: os.into(),
                package_type,
                jvm_impl: Some("openj9".into()),
                download_url: asset.browser_download_url.clone(),
                download_size: Some(asset.size),
                checksum: asset
                    .digest
                    .as_deref()
                    .and_then(|digest| digest.strip_prefix("sha256:"))
                    .map(str::to_owned),
                is_recommended: matches!(major, 17 | 21) && package_type == JavaPackageType::Jre,
                is_experimental: false,
            });
        }
    }
    if builds.is_empty() {
        if let Some(error) = first_error {
            return Err(LauncherError::JavaRuntime(format!(
                "Could not load IBM Semeru builds: {error}"
            )));
        }
    }
    builds.sort_by_key(|build| std::cmp::Reverse(build.major_version));
    Ok(builds)
}
