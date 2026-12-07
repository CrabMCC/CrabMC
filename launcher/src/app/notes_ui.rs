use super::*;
use crab_launcher::core::notes::{load_notes, parse_notes_markdown, save_notes, NoteMarkdownBlock};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) fn build_preview_blocks(markdown: &str) -> ModelRc<NotePreviewBlock> {
    let blocks: Vec<NotePreviewBlock> = parse_notes_markdown(markdown)
        .into_iter()
        .map(|b| match b {
            NoteMarkdownBlock::Heading1(text) => NotePreviewBlock {
                kind: "h1".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Heading2(text) => NotePreviewBlock {
                kind: "h2".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Heading3(text) => NotePreviewBlock {
                kind: "h3".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Paragraph { text, bold, italic } => NotePreviewBlock {
                kind: "p".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold,
                italic,
            },
            NoteMarkdownBlock::Bullet(text) => NotePreviewBlock {
                kind: "bullet".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Ordered { marker, text } => NotePreviewBlock {
                kind: "ordered".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: marker.into(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Checklist { checked, text } => NotePreviewBlock {
                kind: "check".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Quote(text) => NotePreviewBlock {
                kind: "quote".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::CodeBlock(text) => NotePreviewBlock {
                kind: "code".into(),
                text: text.into(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Link { label, url } => NotePreviewBlock {
                kind: "link".into(),
                text: label.into(),
                url: url.into(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
            NoteMarkdownBlock::Separator => NotePreviewBlock {
                kind: "sep".into(),
                text: SharedString::new(),
                url: SharedString::new(),
                marker: SharedString::new(),
                checked: false,
                bold: false,
                italic: false,
            },
        })
        .collect();
    ModelRc::from(Rc::new(VecModel::from(blocks)))
}

pub(super) fn load_instance_notes_ui(edit_win: &EditInstanceWindow, svc: &Services, id: &str) {
    let content = find_instance_by_id(svc, id)
        .map(|(inst, _)| {
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            load_notes(&inst_dir)
        })
        .unwrap_or_default();
    edit_win.set_notes_text(SharedString::from(&content));
    edit_win.set_notes_preview_blocks(build_preview_blocks(&content));
}

/// Flushes current notes synchronously if the Notes tab has content for the active instance.
pub(super) fn flush_instance_notes(edit_win: &EditInstanceWindow, svc: &Services) {
    let id = edit_win.get_instance_id().to_string();
    if id.is_empty() {
        return;
    }
    if let Some((inst, _)) = find_instance_by_id(svc, &id) {
        let inst_dir = svc.paths.instance_dir(&inst.dir_name);
        let content = edit_win.get_notes_text().to_string();
        if !content.is_empty() || crab_launcher::core::notes::notes_file_path(&inst_dir).is_file() {
            let _ = save_notes(&inst_dir, &content);
        }
    }
}

pub(super) fn wire_notes_callbacks(edit_window: &EditInstanceWindow, svc: &Services) {
    let save_seq = Arc::new(AtomicU64::new(0));

    // Load notes when Notes tab is opened
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        edit_window.on_notes_tab_opened(move || {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            load_instance_notes_ui(&w, &svc, &id);
        });
    }

    // Debounced auto-save (600ms) on every edit
    {
        let ew = edit_window.as_weak();
        let svc = svc.clone();
        let seq = Arc::clone(&save_seq);
        edit_window.on_notes_edited(move |text| {
            let Some(w) = ew.upgrade() else { return };
            let id = w.get_instance_id().to_string();
            let Some((inst, _)) = find_instance_by_id(&svc, &id) else {
                return;
            };
            let inst_dir = svc.paths.instance_dir(&inst.dir_name);
            let content = text.to_string();
            let ticket = seq.fetch_add(1, Ordering::SeqCst) + 1;

            let ew_async = ew.clone();
            let seq_async = Arc::clone(&seq);
            svc.rt.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                if seq_async.load(Ordering::SeqCst) != ticket {
                    return;
                }
                let res = tokio::task::spawn_blocking(move || save_notes(&inst_dir, &content))
                    .await
                    .unwrap_or_else(|e| {
                        Err(crab_launcher::error::LauncherError::InvalidMetadata(
                            e.to_string(),
                        ))
                    });
                if let Err(err) = res {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(w) = ew_async.upgrade() {
                            w.set_error_message(SharedString::from(err.to_string()));
                        }
                    });
                }
            });
        });
    }

    // Toggle Edit / Preview: rebuild preview blocks cleanly
    {
        let ew = edit_window.as_weak();
        edit_window.on_notes_preview_toggled(move |preview| {
            if !preview {
                return;
            }
            if let Some(w) = ew.upgrade() {
                let md = w.get_notes_text().to_string();
                w.set_notes_preview_blocks(build_preview_blocks(&md));
            }
        });
    }

    // Open external https/http link from Markdown Preview safely
    {
        let svc = svc.clone();
        edit_window.on_notes_open_link(move |url| {
            let u = url.trim().to_string();
            if u.starts_with("https://") || u.starts_with("http://") {
                svc.rt.spawn_blocking(move || {
                    let _ = open::that(u);
                });
            }
        });
    }
}
