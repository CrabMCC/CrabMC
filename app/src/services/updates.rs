use crate::core::version::{LauncherVersion, current_launcher_version, display_launcher_version};
use flate2::read::GzDecoder;
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

const REPOSITORY: &str = "CrabMCC/CrabMC";
const RELEASE_ASSETS_PREFIX_LOWER: &str = "https://github.com/crabmcc/crabmc/releases/download/";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("Could not connect to GitHub Releases: {0}")]
    Connection(String),
    #[error("GitHub Releases returned HTTP {0}.")]
    HttpStatus(u16),
    #[error("The GitHub Release or update package could not be found (HTTP 404).")]
    NotFound,
    #[error("GitHub Releases returned an unexpected response: {0}")]
    InvalidResponse(String),
    #[error("GitHub's request limit was reached. Please try again later.")]
    RateLimit,
    #[error("The update failed its SHA-256 integrity check.")]
    Integrity,
    #[error("The update was cancelled.")]
    Cancelled,
    #[error("Could not prepare or install the update: {0}")]
    Io(#[from] io::Error),
}

#[derive(Clone, Deserialize)]
pub struct Asset {
    pub name: String,
    size: u64,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Clone)]
pub struct Update {
    pub version: LauncherVersion,
    release: Release,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Format {
    Installer,
    Portable,
    AppImage,
    Tarball,
}

#[derive(Clone)]
pub struct Package {
    pub asset: Asset,
    target: Option<PathBuf>,
    format: Format,
}

fn request(client: &Client, url: &str) -> reqwest::RequestBuilder {
    client
        .get(url)
        .header(
            "User-Agent",
            format!("CrabMC/{}", display_launcher_version()),
        )
        .timeout(Duration::from_secs(300))
}

fn api_request(client: &Client, url: &str) -> reqwest::RequestBuilder {
    request(client, url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .timeout(Duration::from_secs(15))
}

fn is_trusted_release_asset_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with(RELEASE_ASSETS_PREFIX_LOWER) && !url.contains("..")
}

async fn checked(
    url: &str,
    response: Result<Response, reqwest::Error>,
) -> Result<Response, UpdateError> {
    let response = response.map_err(|err| {
        let kind = if err.is_timeout() {
            "request timed out"
        } else if err.is_connect() {
            "connection failed"
        } else {
            "network error"
        };
        tracing::warn!(url, error = %err, "Updater HTTP request failed");
        UpdateError::Connection(kind.to_string())
    })?;
    let status = response.status();
    match status {
        s if s.is_success() => Ok(response),
        StatusCode::TOO_MANY_REQUESTS => {
            tracing::warn!(
                url,
                status = status.as_u16(),
                "GitHub API rate limit reached"
            );
            Err(UpdateError::RateLimit)
        }
        StatusCode::FORBIDDEN
            if response
                .headers()
                .get("x-ratelimit-remaining")
                .is_some_and(|value| value == "0")
                || response.headers().contains_key("retry-after") =>
        {
            tracing::warn!(
                url,
                status = status.as_u16(),
                "GitHub API rate limit reached (403)"
            );
            Err(UpdateError::RateLimit)
        }
        StatusCode::NOT_FOUND => {
            tracing::warn!(url, status = 404, "GitHub Release resource not found");
            Err(UpdateError::NotFound)
        }
        _ => {
            tracing::warn!(
                url,
                status = status.as_u16(),
                "Unexpected HTTP status from GitHub Releases"
            );
            Err(UpdateError::HttpStatus(status.as_u16()))
        }
    }
}

pub async fn check(client: &Client) -> Result<Option<Update>, UpdateError> {
    let current = current_launcher_version();
    let mut latest: Option<Update> = None;
    for page in 1.. {
        let url =
            format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=100&page={page}");
        let response = checked(&url, api_request(client, &url).send().await).await?;
        let releases: Vec<Release> = response.json().await.map_err(|err| {
            tracing::warn!(url, error = %err, "Could not parse GitHub Releases JSON");
            UpdateError::InvalidResponse("invalid JSON payload".to_string())
        })?;
        let last_page = releases.len() < 100;
        for release in releases
            .into_iter()
            .filter(|release| !release.draft && !release.prerelease)
        {
            let Some(version) = LauncherVersion::parse(&release.tag_name) else {
                continue;
            };
            if version > current
                && latest
                    .as_ref()
                    .is_none_or(|latest| version > latest.version)
            {
                latest = Some(Update { version, release });
            }
        }
        if last_page {
            return Ok(latest);
        }
    }
    unreachable!()
}

impl Update {
    pub fn release_notes(&self) -> String {
        format!(
            "https://github.com/{REPOSITORY}/releases/tag/{}",
            self.release.tag_name
        )
    }

    pub fn package(&self) -> Option<Package> {
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            _ => return None,
        };
        let exe = std::env::current_exe().ok()?;
        let parent = exe.parent()?;
        let (format, suffix, target) = if cfg!(windows) {
            if ["portable.txt", "crab-portable"]
                .iter()
                .any(|name| parent.join(name).is_file())
            {
                (Format::Portable, "-portable.zip", Some(exe))
            } else {
                let installed =
                    parent.join("unins000.exe").is_file() && parent.join("unins000.dat").is_file();
                (Format::Installer, "-setup.exe", installed.then_some(exe))
            }
        } else if cfg!(target_os = "linux") {
            if let Some(appimage) = std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .filter(|path| path.is_file())
            {
                (Format::AppImage, ".AppImage", appimage.canonicalize().ok())
            } else {
                let official = parent.join("install-desktop.sh").is_file()
                    && parent.join("README-LINUX.txt").is_file();
                (Format::Tarball, ".tar.gz", official.then_some(exe))
            }
        } else {
            return None;
        };
        let os = std::env::consts::OS;
        let calver_name = format!("Crab-{}-{os}-{arch}{suffix}", self.version);
        let semver_name = format!(
            "Crab-{}-{os}-{arch}{suffix}",
            self.version.to_semver_string()
        );
        let asset = self
            .release
            .assets
            .iter()
            .find(|asset| asset.name == calver_name || asset.name == semver_name)?
            .clone();
        // Binários vindos de uma distribuição externa ficam a cargo do gerenciador que os instalou.
        let target = target.filter(|path| {
            !path.starts_with("/usr")
                && !path.starts_with("/nix/store")
                && !path.starts_with("/app")
                && !path.starts_with("/snap")
        });
        Some(Package {
            asset,
            target,
            format,
        })
    }
}

async fn asset_response(client: &Client, asset: &Asset) -> Result<Response, UpdateError> {
    if !is_trusted_release_asset_url(&asset.browser_download_url) {
        tracing::warn!(
            asset = %asset.name,
            url = %asset.browser_download_url,
            "Rejected untrusted release asset URL"
        );
        return Err(UpdateError::InvalidResponse(
            "unexpected asset download URL".to_string(),
        ));
    }
    checked(
        &asset.browser_download_url,
        request(client, &asset.browser_download_url).send().await,
    )
    .await
}

fn parse_sha256(value: &str) -> Option<[u8; 32]> {
    hex::decode(value).ok()?.try_into().ok()
}

async fn checksum(
    client: &Client,
    update: &Update,
    asset: &Asset,
) -> Result<[u8; 32], UpdateError> {
    if let Some(digest) = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
    {
        return parse_sha256(digest).ok_or(UpdateError::Integrity);
    }
    let sums = update
        .release
        .assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS.txt")
        .filter(|asset| asset.size <= 65_536)
        .ok_or(UpdateError::Integrity)?;
    let mut response = asset_response(client, sums).await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|err| {
        tracing::warn!(asset = %asset.name, error = %err, "Failed while reading SHA256SUMS.txt");
        UpdateError::Connection("interrupted while reading checksums".to_string())
    })? {
        if bytes.len() + chunk.len() > 65_536 {
            return Err(UpdateError::Integrity);
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8_lossy(&bytes)
        .lines()
        .find_map(|line| {
            let (hash, name) = line.split_once(' ')?;
            (name.trim_start().trim_start_matches('*') == asset.name)
                .then(|| parse_sha256(hash))
                .flatten()
        })
        .ok_or(UpdateError::Integrity)
}

pub struct VerifiedDownload {
    folder: tempfile::TempDir,
    digest: [u8; 32],
}

pub async fn download(
    client: &Client,
    update: &Update,
    package: &Package,
    directory: &Path,
    cancel: CancellationToken,
    mut progress: impl FnMut(u64, u64, u64),
) -> Result<VerifiedDownload, UpdateError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(UpdateError::Cancelled),
        result = async {
            let asset = &package.asset;
            let digest = checksum(client, update, asset).await?;
            let mut response = asset_response(client, asset).await?;
            tokio::fs::create_dir_all(directory).await?;
            let folder = tempfile::Builder::new().prefix("Crab-update-").tempdir_in(directory)?;
            let mut file = tokio::fs::File::create(folder.path().join(&asset.name)).await?;
            let mut hash = Sha256::new();
            let started = Instant::now();
            let mut last = started;
            let mut bytes = 0;
            while let Some(chunk) = response.chunk().await.map_err(|err| {
                tracing::warn!(asset = %asset.name, error = %err, "Interrupted while downloading update package");
                UpdateError::Connection("download interrupted".to_string())
            })? {
                bytes += chunk.len() as u64;
                if bytes > asset.size {
                    return Err(UpdateError::Integrity);
                }
                file.write_all(&chunk).await?;
                hash.update(&chunk);
                if bytes == asset.size || last.elapsed() >= Duration::from_millis(100) {
                    last = Instant::now();
                    progress(bytes, asset.size, (bytes as f64 / started.elapsed().as_secs_f64()) as u64);
                }
            }
            if bytes != asset.size || hash.finalize().as_slice() != digest {
                return Err(UpdateError::Integrity);
            }
            file.sync_all().await?;
            Ok(VerifiedDownload { folder, digest })
        } => result,
    }
}

#[derive(Serialize, Deserialize)]
struct InstallPlan {
    artifact: PathBuf,
    target: PathBuf,
    format: Format,
    digest: [u8; 32],
    version: String,
    parent_pid: u32,
}

pub enum PreparedUpdate {
    Manual(PathBuf),
    Restart(std::process::ChildStdin, PathBuf),
}

pub fn prepare(
    download: VerifiedDownload,
    package: Package,
    version: LauncherVersion,
    allow_restart: bool,
) -> io::Result<PreparedUpdate> {
    let artifact = download.folder.path().join(package.asset.name);
    let Some(target) = package.target.filter(|_| allow_restart) else {
        let _ = download.folder.keep();
        return Ok(PreparedUpdate::Manual(artifact));
    };
    // Testa a escrita antes de fechar o launcher; instalações protegidas usam o arquivo verificado manualmente.
    if tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new("."))).is_err() {
        let _ = download.folder.keep();
        return Ok(PreparedUpdate::Manual(artifact));
    }
    let plan = InstallPlan {
        artifact: artifact.clone(),
        target,
        format: package.format,
        digest: download.digest,
        version: version.to_string(),
        parent_pid: std::process::id(),
    };
    let helper = spawn_helper(download.folder.path(), &plan);
    let _ = download.folder.keep();
    match helper {
        Ok(stdin) => Ok(PreparedUpdate::Restart(stdin, artifact)),
        Err(error) => {
            tracing::warn!("Could not start launcher update helper: {error}");
            Ok(PreparedUpdate::Manual(artifact))
        }
    }
}

fn spawn_helper(folder: &Path, plan: &InstallPlan) -> io::Result<std::process::ChildStdin> {
    let current_exe = std::env::current_exe()?;
    let helper = if cfg!(windows) {
        let helper_dir = folder.join("helper");
        fs::create_dir(&helper_dir)?;
        let helper = helper_dir.join("crab-update-helper.exe");
        fs::copy(&current_exe, &helper)?;
        if let Some(parent) = current_exe.parent() {
            for entry in fs::read_dir(parent)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if entry.file_type()?.is_file()
                    && name.ends_with(".dll")
                    && (name.starts_with("vcruntime") || name.starts_with("msvcp"))
                {
                    fs::copy(entry.path(), helper_dir.join(entry.file_name()))?;
                }
            }
        }
        helper
    } else {
        current_exe
    };
    let mut child = Command::new(helper)
        .arg("--apply-launcher-update")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("update helper stdin is piped");
    let stdout = child.stdout.take().expect("update helper stdout is piped");
    serde_json::to_writer(&mut stdin, plan)?;
    stdin.write_all(b"\n")?;
    let mut ready = String::new();
    io::BufReader::new(stdout).read_line(&mut ready)?;
    if ready != "ready\n" {
        return Err(io::Error::other("The launcher update helper did not start"));
    }
    Ok(stdin)
}

pub fn run_helper() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut line = String::new();
    input.read_line(&mut line)?;
    let plan: InstallPlan = serde_json::from_str(&line)?;
    #[cfg(windows)]
    let parent = windows_parent::Parent::open(plan.parent_pid)?;
    let mut output = io::stdout().lock();
    output.write_all(b"ready\n")?;
    output.flush()?;
    drop(output);
    line.clear();
    input.read_line(&mut line)?;
    if line == "cancel\n" {
        let _ = fs::remove_file(&plan.artifact);
        return Ok(());
    }
    if line != "install\n" {
        return Ok(());
    }
    line.clear();
    // O pipe só fecha quando o processo principal sai e libera o executável.
    if input.read_line(&mut line)? != 0 {
        return Err(io::Error::other("Unexpected update input"));
    }
    #[cfg(windows)]
    parent.wait()?;
    if let Err(error) = install(&plan) {
        launch_command(&plan)
            .env("CRAB_UPDATE_FAILED", &plan.artifact)
            .env("CRAB_UPDATE_ERROR", error.to_string())
            .spawn()?;
        return Err(error);
    }
    let _ = fs::remove_file(&plan.artifact);
    if let Some(folder) = plan.artifact.parent() {
        let _ = fs::remove_dir(folder);
    }
    Ok(())
}

fn launch_command(plan: &InstallPlan) -> Command {
    launch_binary(plan, &plan.target)
}

fn launch_binary(plan: &InstallPlan, binary: &Path) -> Command {
    let mut command = Command::new(binary);
    if let Some(parent) = plan.target.parent() {
        command.current_dir(parent);
    }
    if matches!(plan.format, Format::AppImage) {
        for key in ["APPIMAGE", "APPDIR", "OWD", "ARGV0"] {
            command.env_remove(key);
        }
    }
    command
}

fn install(plan: &InstallPlan) -> io::Result<()> {
    let mut file = File::open(&plan.artifact)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if hash.finalize().as_slice() != plan.digest {
        return Err(io::Error::other("SHA-256 mismatch"));
    }
    drop(file);
    let parent = plan
        .target
        .parent()
        .ok_or_else(|| io::Error::other("Missing installation directory"))?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(parent.join(".crab-launcher-update.lock"))?;
    lock.try_lock().map_err(io::Error::other)?;
    let version = LauncherVersion::parse(&plan.version)
        .ok_or_else(|| io::Error::other(format!("Invalid target version: {}", plan.version)))?;
    if read_version(plan, &plan.target)? >= version {
        launch_command(plan).spawn()?;
        return Ok(());
    }
    let staging = tempfile::tempdir_in(parent)?;
    let name = plan
        .target
        .file_name()
        .ok_or_else(|| io::Error::other("Missing launcher filename"))?;
    let replacement = staging.path().join(name);
    let backup = staging.path().join("previous-launcher");
    let install_result = if matches!(plan.format, Format::Installer) {
        // O instalador controla os demais arquivos e atalhos; guarde o binário também
        // caso o instalador falhe ou não entregue a versão esperada.
        fs::copy(&plan.target, &backup)?;
        run_installer(plan).and_then(|()| verify_version(plan, &plan.target, &version))
    } else {
        stage_binary(plan, &replacement)?;
        verify_version(plan, &replacement, &version)?;
        fs::hard_link(&plan.target, &backup)
            .or_else(|_| fs::copy(&plan.target, &backup).map(|_| ()))?;
        replace_file(&replacement, &plan.target)?;
        Ok(())
    };
    if let Err(error) = install_result.and_then(|()| launch_command(plan).spawn().map(|_| ())) {
        if let Err(restore_error) = replace_file(&backup, &plan.target) {
            let saved = staging.keep();
            return Err(io::Error::other(format!(
                "{error}; {restore_error}; backup: {}",
                saved.display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

fn read_version(plan: &InstallPlan, binary: &Path) -> io::Result<LauncherVersion> {
    let mut output = tempfile::tempfile()?;
    let mut child = launch_binary(plan, binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= Duration::from_secs(45) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Launcher version check timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    use io::{Read, Seek};
    output.rewind()?;
    let mut text = String::new();
    output.take(256).read_to_string(&mut text)?;
    let version = text.lines().find_map(|line| {
        line.strip_prefix("crabmc ")
            .or_else(|| line.strip_prefix("crabrun "))
            .or_else(|| line.strip_prefix("CrabMC "))
            .or_else(|| line.strip_prefix("crab-launcher "))
    });
    match (status.success(), version) {
        (true, Some(version)) => LauncherVersion::parse(version.trim()).ok_or_else(|| {
            io::Error::other(format!("Invalid reported version: {}", version.trim()))
        }),
        _ => Err(io::Error::other("Launcher did not report its version")),
    }
}

fn verify_version(plan: &InstallPlan, binary: &Path, expected: &LauncherVersion) -> io::Result<()> {
    if &read_version(plan, binary)? == expected {
        Ok(())
    } else {
        Err(io::Error::other("Unexpected version in the update package"))
    }
}

fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    let started = Instant::now();
    loop {
        match fs::rename(from, to) {
            Err(error)
                if cfg!(windows)
                    && error.kind() == io::ErrorKind::PermissionDenied
                    && started.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn stage_binary(plan: &InstallPlan, replacement: &Path) -> io::Result<()> {
    let mut output = File::create(replacement)?;
    match plan.format {
        Format::AppImage => {
            io::copy(&mut File::open(&plan.artifact)?, &mut output)?;
        }
        Format::Portable => {
            let mut archive = zip::ZipArchive::new(File::open(&plan.artifact)?)?;
            let folder = archive_folder(plan)?;
            let entry_name = [
                format!("{folder}/CrabMC.exe"),
                format!("{folder}/crabmc.exe"),
                format!("{folder}/crab-launcher.exe"),
            ]
            .into_iter()
            .find(|candidate| archive.index_for_name(candidate).is_some())
            .ok_or_else(|| io::Error::other("Launcher executable is missing from the archive"))?;
            let mut binary = archive.by_name(&entry_name)?;
            if !binary.is_file() || binary.is_symlink() {
                return Err(io::Error::other(
                    "Invalid launcher executable in the archive",
                ));
            }
            io::copy(&mut binary, &mut output)?;
        }
        Format::Tarball => {
            let folder = archive_folder(plan)?;
            let candidates = [
                format!("{folder}/crabrun"),
                format!("{folder}/crabmc"),
                format!("{folder}/crab-launcher"),
            ];
            let mut archive = tar::Archive::new(GzDecoder::new(File::open(&plan.artifact)?));
            let mut found = false;
            for entry in archive.entries()? {
                let mut entry = entry?;
                let p = entry.path()?;
                if candidates.iter().any(|c| p.as_ref() == Path::new(c))
                    && entry.header().entry_type().is_file()
                {
                    io::copy(&mut entry, &mut output)?;
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(io::Error::other(
                    "Launcher executable is missing from the archive",
                ));
            }
        }
        Format::Installer => unreachable!(),
    }
    output.set_permissions(fs::metadata(&plan.target)?.permissions())?;
    output.sync_all()
}

fn archive_folder(plan: &InstallPlan) -> io::Result<&str> {
    plan.artifact
        .file_stem()
        .and_then(|name| name.to_str())
        .map(|name| name.strip_suffix(".tar").unwrap_or(name))
        .ok_or_else(|| io::Error::other("Invalid update archive name"))
}

fn run_installer(plan: &InstallPlan) -> io::Result<()> {
    let parent = plan
        .target
        .parent()
        .ok_or_else(|| io::Error::other("Missing installation directory"))?;
    let mut destination = std::ffi::OsString::from("/DIR=");
    destination.push(parent);
    let status = Command::new(&plan.artifact)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/NOCLOSEAPPLICATIONS",
        ])
        .arg(destination)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("Installer exited with {status}")));
    }
    Ok(())
}

#[cfg(windows)]
mod windows_parent {
    use std::ffi::c_void;
    use std::io;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub(super) struct Parent(*mut c_void);

    impl Parent {
        pub(super) fn open(pid: u32) -> io::Result<Self> {
            const SYNCHRONIZE: u32 = 0x0010_0000;
            let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
            if handle.is_null() {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self(handle))
            }
        }

        pub(super) fn wait(&self) -> io::Result<()> {
            const WAIT_TIMEOUT: u32 = 258;
            match unsafe { WaitForSingleObject(self.0, 15_000) } {
                0 => Ok(()),
                WAIT_TIMEOUT => Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Launcher did not exit",
                )),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    impl Drop for Parent {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_release_asset_url_accepts_mixed_case_repo_and_rejects_untrusted_urls() {
        assert!(is_trusted_release_asset_url(
            "https://github.com/CrabMCC/CrabMC/releases/download/v0.1.10/Crab-0.1.10-windows-x64-setup.exe"
        ));
        assert!(is_trusted_release_asset_url(
            "https://github.com/crabmcc/crabmc/releases/download/v0.1.10/Crab-0.1.10-linux-x64.AppImage"
        ));
        assert!(!is_trusted_release_asset_url(
            "http://github.com/CrabMCC/CrabMC/releases/download/v0.1.10/Crab-0.1.10-linux-x64.AppImage"
        ));
        assert!(!is_trusted_release_asset_url(
            "https://evil.example/CrabMCC/CrabMC/releases/download/v0.1.10/payload.exe"
        ));
        assert!(!is_trusted_release_asset_url(
            "https://github.com/CrabMCC/CrabMC/releases/download/../other/file"
        ));
    }
}
