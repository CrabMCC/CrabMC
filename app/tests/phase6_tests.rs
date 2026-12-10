use crab_launcher::core::tasks::{TaskControl, TaskState};
use crab_launcher::error::LauncherError;
use crab_launcher::services::download::{DownloadManager, DownloadRequest};
use sha1::{Digest, Sha1};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Regressão: garante que `CrabContextMenu` dimensiona-se intrinsecamente pelo conteúdo
/// (`menu-layout.preferred-height`) em vez de herdar `parent.height` da janela, e que
/// `CrabDropdown` usa `PopupWindow` com altura intrínseca sem `ListView`.
#[test]
fn popup_components_use_intrinsic_sizing_without_inheriting_parent_height() {
    let context_menu_src = std::fs::read_to_string("ui/components/context-menu.slint")
        .expect("context-menu.slint must exist");
    assert!(
        context_menu_src.contains("menu-layout.preferred-height"),
        "CrabContextMenu must bind height to menu-layout.preferred-height"
    );
    assert!(
        context_menu_src.contains("vertical-stretch: 0;"),
        "CrabContextMenu must set vertical-stretch: 0"
    );

    let dropdown_src =
        std::fs::read_to_string("ui/components/dropdown.slint").expect("dropdown.slint must exist");
    assert!(
        dropdown_src.contains("PopupWindow"),
        "CrabDropdown must render inside PopupWindow"
    );
    assert!(
        dropdown_src.contains("content-height"),
        "CrabDropdown must compute intrinsic content-height from options"
    );
    assert!(
        !dropdown_src.contains("ListView"),
        "CrabDropdown must not use ListView inside PopupWindow"
    );
}

/// Testa transições reais de Pause/Resume e limpeza segura de arquivos temporários
/// sem tocar em arquivos compartilhados validados.
#[tokio::test]
async fn task_control_pause_resume_and_safe_temp_cleanup() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let shared_lib = tmp.path().join("shared-library.jar");
    let temp_part = tmp.path().join("downloading.jar.part");
    tokio::fs::write(&shared_lib, b"valid-shared-lib")
        .await
        .unwrap();
    tokio::fs::write(&temp_part, b"partial-data").await.unwrap();

    let ctrl = TaskControl::new("task-1");
    assert_eq!(ctrl.state(), TaskState::Queued);
    ctrl.checkpoint().await.unwrap();
    assert_eq!(ctrl.state(), TaskState::Running);

    ctrl.register_temp_path(temp_part.clone());
    ctrl.request_pause();
    assert_eq!(ctrl.state(), TaskState::Pausing);

    let ctrl_clone = ctrl.clone();
    let waiter = tokio::spawn(async move { ctrl_clone.checkpoint().await });

    // Aguarda entrar em Paused e depois retoma
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert_eq!(ctrl.state(), TaskState::Paused);

    ctrl.request_resume();
    waiter.await.unwrap().unwrap();
    assert_eq!(ctrl.state(), TaskState::Running);

    // Abort + rollback seguro
    ctrl.request_cancel();
    assert!(matches!(
        ctrl.checkpoint().await,
        Err(LauncherError::Cancelled)
    ));
    let removed = ctrl.cleanup_temp_paths().await;
    assert_eq!(removed, 1);
    assert!(!temp_part.exists(), "temp .part file must be removed");
    assert!(
        shared_lib.exists(),
        "shared validated library must NEVER be removed"
    );
}

/// Testa retomada real de download parcial via HTTP Range (`206 Partial Content`)
/// preservando verificação SHA-1 completa.
#[tokio::test]
async fn download_manager_resumes_partial_file_via_http_range() {
    let payload = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let expected_sha1 = hex::encode(Sha1::digest(payload));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let n = socket.read(&mut buf).await.unwrap();
        let req_str = String::from_utf8_lossy(&buf[..n]);

        let offset = req_str
            .lines()
            .find_map(|l| {
                let lower = l.to_ascii_lowercase();
                lower
                    .strip_prefix("range: bytes=")
                    .and_then(|rest| rest.split('-').next())
                    .and_then(|num| num.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);

        let slice = &payload[offset..];
        let header = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
            slice.len(),
            offset,
            payload.len() - 1,
            payload.len()
        );
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(slice).await.unwrap();
    });

    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("artifact.bin");
    let part = tmp.path().join("artifact.bin.part");
    // Escreve os primeiros 20 bytes simulando um download pausado anteriormente
    tokio::fs::write(&part, &payload[..20]).await.unwrap();

    let dm = DownloadManager::new(reqwest::Client::new(), 4);
    let ctrl = TaskControl::new("resume-test");
    let bytes_seen = Arc::new(AtomicU64::new(0));
    let bytes_cb = bytes_seen.clone();

    let req = DownloadRequest {
        url: format!("http://{addr}/artifact.bin"),
        destination: dest.clone(),
        expected_sha1: Some(expected_sha1),
        expected_size: Some(payload.len() as u64),
    };

    let total = dm
        .download_file_controlled(&req, &ctrl, move |b| {
            bytes_cb.fetch_add(b, Ordering::Relaxed);
        })
        .await
        .expect("resumed download must succeed");

    server.await.unwrap();
    assert_eq!(total, payload.len() as u64);
    assert_eq!(
        bytes_seen.load(Ordering::Relaxed),
        (payload.len() - 20) as u64,
        "only remaining bytes should be downloaded via Range"
    );
    assert!(
        !part.exists(),
        ".part must be moved atomically to destination"
    );
    let final_bytes = tokio::fs::read(&dest).await.unwrap();
    assert_eq!(final_bytes, payload);
}

/// Regressão: verifica posicionamento dinâmico da toolbar inferior, avatar monocromático,
/// remoção do cabeçalho Ungrouped, ícone Default temático e botão OK nas configurações.
#[test]
fn layout_engine_toolbar_popups_avatar_and_theme_default_icon_regressions() {
    let app_src = std::fs::read_to_string("ui/app.slint").unwrap();
    assert!(
        app_src.contains("root.toolbar-position == \"bottom\"")
            && app_src.contains("root.folders-btn-y - self.height - 6px")
            && app_src.contains("root.accounts-btn-y - self.height - 6px"),
        "Folders and Accounts menus must open upward from button bounds when toolbar is docked at the bottom"
    );
    assert!(
        app_src.contains("if !section.is-ungrouped: Rectangle"),
        "Ungrouped placeholder header must not be rendered in Instance Grid"
    );
    let status_bar_src = std::fs::read_to_string("ui/components/status-bar.slint").unwrap();
    assert!(
        status_bar_src.contains("text: @tr(\"Played:\");")
            && status_bar_src.contains("root.selected-instance-playtime"),
        "Played and Last played must be rendered in the Status Bar"
    );

    let sidebar_src = std::fs::read_to_string("ui/views/sidebar.slint").unwrap();
    assert!(
        !sidebar_src.contains("Played: "),
        "Played must be removed from Instance Information Panel"
    );
    assert!(
        sidebar_src.contains("colorize: Theme.accent;"),
        "Default instance icon in sidebar must use Theme.accent"
    );

    let card_src = std::fs::read_to_string("ui/components/instance-card.slint").unwrap();
    assert!(
        card_src.contains("colorize: Theme.accent;"),
        "Default instance icon in InstanceCard must use Theme.accent"
    );

    let avatar = image::open("resources/icons/misc/steve-head.png")
        .unwrap()
        .into_rgba8();
    assert_eq!(avatar.dimensions(), (64, 64));
    assert!(
        avatar
            .pixels()
            .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]),
        "Offline Steve avatar must remain monochrome"
    );

    let cg_src = std::fs::read_to_string("ui/views/change-group-window.slint").unwrap();
    assert!(
        cg_src.contains("Rename Group") && cg_src.contains("Delete Group"),
        "Change Group window must expose Rename Group and Delete Group context menu"
    );
}
