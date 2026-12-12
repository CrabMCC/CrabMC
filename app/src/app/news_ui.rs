use std::rc::Rc;
use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, ModelRc, SharedString};

use crab_launcher::services::news::{NewsDocument, fetch_remote_news, load_cached_news};

use super::{
    MainWindow, NewsWindow, Services, Theme, ThemeBroadcaster, localization, notes_ui,
    window_positioning, window_sizes,
};

pub(super) fn wire(main_window: &MainWindow, broadcaster: &ThemeBroadcaster, svc: &Services) {
    let current_doc: Arc<Mutex<Option<NewsDocument>>> = Arc::new(Mutex::new(None));
    let dialog_slot = super::DialogSlot::<NewsWindow>::default();

    // Background non-blocking load: reads local cache immediately, then fetches GitHub Raw if stale/missing.
    {
        let mw_weak = main_window.as_weak();
        let doc_arc = Arc::clone(&current_doc);
        let client = svc.http_client.clone();
        let cache_dir = svc.paths.cache_dir.clone();
        svc.rt.spawn(async move {
            let cached = {
                let dir = cache_dir.clone();
                tokio::task::spawn_blocking(move || load_cached_news(&dir))
                    .await
                    .ok()
                    .flatten()
            };

            let mut needs_remote = true;
            if let Some((doc, is_fresh)) = cached {
                needs_remote = !is_fresh;
                if let Ok(mut g) = doc_arc.lock() {
                    *g = Some(doc.clone());
                }
                let mw_c = mw_weak.clone();
                let headline = doc.headline;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(mw) = mw_c.upgrade() {
                        mw.set_news_headline(SharedString::from(headline));
                        mw.set_has_news(true);
                    }
                });
            }

            if needs_remote && let Ok(doc) = fetch_remote_news(&client, &cache_dir).await {
                if let Ok(mut g) = doc_arc.lock() {
                    *g = Some(doc.clone());
                }
                let mw_c = mw_weak.clone();
                let headline = doc.headline;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(mw) = mw_c.upgrade() {
                        mw.set_news_headline(SharedString::from(headline));
                        mw.set_has_news(true);
                    }
                });
            }
        });
    }

    // Open independent NewsWindow when clicking the News Toolbar headline or "More News".
    let mw_weak = main_window.as_weak();
    let tb = broadcaster.clone();
    let svc_open = svc.clone();
    let doc_open = Arc::clone(&current_doc);

    main_window.on_open_news_clicked(move || {
        let win = {
            let mut slot = dialog_slot.borrow_mut();
            if let Some(existing) = slot.as_ref() {
                existing.0.clone_strong()
            } else {
                let created = match NewsWindow::new() {
                    Ok(w) => w,
                    Err(err) => {
                        tracing::error!("Failed to create NewsWindow: {err}");
                        return;
                    }
                };
                tb.apply_cached_to_theme(&created.global::<Theme>(), false);
                tb.set_news(created.as_weak());
                window_sizes::remember(created.window(), "news");

                {
                    let nw = created.as_weak();
                    let owner = Rc::downgrade(&dialog_slot);
                    created.on_close_clicked(move || {
                        if let (Some(w), Some(slot)) = (nw.upgrade(), owner.upgrade()) {
                            super::close_dialog(&w, &slot, "news_component_destroyed");
                        }
                    });
                    let weak = created.as_weak();
                    created.window().on_close_requested(move || {
                        if let Some(w) = weak.upgrade() {
                            w.invoke_close_clicked();
                        }
                        slint::CloseRequestResponse::KeepWindowShown
                    });
                }

                {
                    created.on_open_link(|url| {
                        let u = url.trim();
                        if u.starts_with("https://") || u.starts_with("http://") {
                            let _ = crab_launcher::platform::open_url(u);
                        }
                    });
                }

                {
                    let nw = created.as_weak();
                    let mw_r = mw_weak.clone();
                    let doc_r = Arc::clone(&doc_open);
                    let client = svc_open.http_client.clone();
                    let cache_dir = svc_open.paths.cache_dir.clone();
                    let rt = svc_open.rt.clone();
                    let mut refresh = None;
                    created.on_refresh_clicked(move || {
                        if let Some(w) = nw.upgrade() {
                            w.set_is_loading(true);
                            w.set_status_text(localization::message("Refreshing news..."));
                        }
                        let nw_c = nw.clone();
                        let mw_c = mw_r.clone();
                        let doc_c = Arc::clone(&doc_r);
                        let client_c = client.clone();
                        let cache_c = cache_dir.clone();
                        refresh.take();
                        refresh = Some(super::CatalogTask(rt.spawn(async move {
                            let res = fetch_remote_news(&client_c, &cache_c).await;
                            let _ = slint::invoke_from_event_loop(move || match res {
                                Ok(doc) => {
                                    if let Ok(mut g) = doc_c.lock() {
                                        *g = Some(doc.clone());
                                    }
                                    if let Some(mw) = mw_c.upgrade() {
                                        mw.set_news_headline(SharedString::from(&doc.headline));
                                        mw.set_has_news(true);
                                    }
                                    if let Some(w) = nw_c.upgrade() {
                                        w.set_is_loading(false);
                                        w.set_blocks(notes_ui::build_preview_blocks(&doc.markdown));
                                        w.set_status_text(SharedString::new());
                                    }
                                }
                                Err(err) => {
                                    if let Some(w) = nw_c.upgrade() {
                                        w.set_is_loading(false);
                                        w.set_status_text(SharedString::from(err.to_string()));
                                    }
                                }
                            });
                        })));
                    });
                }

                *slot = Some(super::DialogSession(created.clone_strong()));
                created
            }
        };

        let existing_doc = doc_open.lock().ok().and_then(|g| g.clone());
        if let Some(doc) = existing_doc {
            win.set_is_loading(false);
            win.set_blocks(notes_ui::build_preview_blocks(&doc.markdown));
            win.set_status_text(SharedString::new());
        } else {
            win.set_blocks(ModelRc::default());
            win.invoke_refresh_clicked();
        }

        match mw_weak.upgrade() {
            Some(mw) => {
                window_positioning::show_centered_over(win.window(), mw.window(), 680.0, 540.0);
            }
            _ => {
                window_positioning::show_centered_on_screen(
                    win.window(),
                    "news",
                    680.0,
                    540.0,
                    None,
                );
            }
        }
    });
}
