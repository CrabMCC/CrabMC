use super::*;

/// Especificação portátil (`Send`) de um slot na janela unificada `TaskProgressWindow`.
#[derive(Debug, Clone)]
pub(super) struct TaskSlotSpec {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub status: String,
    pub progress: f32,
    pub detail: String,
    pub icon_path: Option<std::path::PathBuf>,
}

impl TaskSlotSpec {
    pub(super) fn queued(
        id: impl Into<String>,
        name: impl Into<String>,
        provider: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            provider: provider.into(),
            status: "Queued".to_string(),
            progress: 0.0,
            detail: String::new(),
            icon_path: None,
        }
    }

    pub(super) fn waiting(
        id: impl Into<String>,
        name: impl Into<String>,
        provider: impl Into<String>,
        icon_path: Option<std::path::PathBuf>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            provider: provider.into(),
            status: "Waiting".to_string(),
            progress: 0.0,
            detail: String::new(),
            icon_path,
        }
    }

    pub(super) fn running(
        id: impl Into<String>,
        name: impl Into<String>,
        provider: impl Into<String>,
        status: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            provider: provider.into(),
            status: status.into(),
            progress: 0.0,
            detail: String::new(),
            icon_path: None,
        }
    }

    fn into_row(self) -> DownloadTaskRow {
        let (icon, has_icon) = self
            .icon_path
            .as_deref()
            .filter(|p| p.is_file())
            .and_then(|p| Image::load_from_path(p).ok())
            .map(|img| (img, true))
            .unwrap_or_else(|| (Image::default(), false));
        DownloadTaskRow {
            id: SharedString::from(self.id),
            name: SharedString::from(self.name),
            provider: SharedString::from(self.provider),
            icon,
            has_icon,
            progress: self.progress.clamp(0.0, 1.0),
            status: SharedString::from(self.status),
            bytes_text: SharedString::from(self.detail),
        }
    }
}

/// Inicia uma nova sessão isolada na `TaskProgressWindow`, com opção de `WindowModal` sobre o dono.
pub(super) fn begin_session_on_ui(
    owner: Option<&slint::Window>,
    title: impl Into<String>,
    kind: impl Into<String>,
    can_pause: bool,
    slots: Vec<TaskSlotSpec>,
) -> u64 {
    let op_id = next_task_op_id();
    ACTIVE_TASK_OP_ID.store(op_id, std::sync::atomic::Ordering::SeqCst);
    TASK_PAUSED.store(false, std::sync::atomic::Ordering::Relaxed);
    let title = title.into();
    let kind = kind.into();
    let total = slots.len() as i32;
    let rows: Vec<DownloadTaskRow> = slots.into_iter().map(TaskSlotSpec::into_row).collect();
    with_task_progress(|tp| {
        tp.set_task_title(localization::message(&title));
        tp.set_task_kind(SharedString::from(&kind));
        tp.set_step_text(localization::message(&title));
        tp.set_task_stage(localization::message(&title));
        tp.set_task_state(SharedString::from("Running"));
        tp.set_overall_progress(0.0);
        tp.set_overall_percent_text(SharedString::from("0%"));
        tp.set_progress(0.0);
        tp.set_percent_text(SharedString::from("0%"));
        tp.set_files_text(SharedString::new());
        tp.set_bytes_text(SharedString::new());
        tp.set_speed_text(SharedString::new());
        tp.set_eta_text(SharedString::new());
        tp.set_error_message(SharedString::new());
        tp.set_indeterminate(false);
        tp.set_can_pause(can_pause);
        tp.set_is_paused(false);
        tp.set_is_cancelling(false);
        tp.set_completed_count(0);
        tp.set_total_count(total);
        tp.set_download_items(ModelRc::from(Rc::new(VecModel::from(rows))));
        tp.set_elapsed_seconds(0);
        tp.set_is_finished(false);
        if let Some(owner_win) = owner {
            window_positioning::show_modal_over(tp.window(), owner_win, 580.0, 390.0);
        } else {
            let centered_over_setup = SETUP_WIN.with(|cell| {
                if let Some(setup) = cell.borrow().as_ref().and_then(|w| w.upgrade())
                    && setup.window().is_visible()
                {
                    window_positioning::position_over_parent_before_show(
                        tp.window(),
                        setup.window(),
                        580.0,
                        390.0,
                    );
                    return true;
                }
                false
            });
            if !centered_over_setup {
                MAIN_WIN.with(|cell| {
                    if let Some(main) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                        window_positioning::position_over_parent_before_show(
                            tp.window(),
                            main.window(),
                            580.0,
                            390.0,
                        );
                    }
                });
            }
            let _ = tp.show();
        }
    });
    op_id
}

/// Atualiza um único slot da `TaskProgressWindow` com status, progresso real, detalhe e velocidade global.
pub(super) fn update_slot(
    op_id: u64,
    idx: usize,
    step_text: Option<String>,
    status: impl Into<String>,
    progress: f32,
    detail: Option<String>,
    speed_text: Option<String>,
) {
    let status = status.into();
    let _ = slint::invoke_from_event_loop(move || {
        with_task_progress_op(op_id, |tp| {
            let paused_now = TASK_PAUSED.load(std::sync::atomic::Ordering::Relaxed);
            if let Some(step) = step_text {
                tp.set_step_text(SharedString::from(step));
            }
            if let Some(speed) = speed_text {
                tp.set_speed_text(if paused_now {
                    SharedString::new()
                } else {
                    SharedString::from(speed)
                });
            }
            let items = tp.get_download_items();
            let count = items.row_count();
            if idx < count
                && let Some(mut row) = items.row_data(idx)
            {
                row.progress = progress.clamp(0.0, 1.0);
                row.status = if paused_now && status == "Downloading" {
                    SharedString::from("Paused")
                } else {
                    SharedString::from(&status)
                };
                if let Some(d) = detail {
                    row.bytes_text = SharedString::from(d);
                }
                items.set_row_data(idx, row);
            }
            recompute_overall(tp, &items);
        });
    });
}

/// Inicia uma nova sessão isolada na `TaskProgressWindow`, zerando qualquer estado residual
/// de operações anteriores e retornando o `op_id` único da operação.
pub(super) fn begin_session(
    title: impl Into<String>,
    kind: impl Into<String>,
    can_pause: bool,
    slots: Vec<TaskSlotSpec>,
) -> u64 {
    let op_id = next_task_op_id();
    ACTIVE_TASK_OP_ID.store(op_id, std::sync::atomic::Ordering::SeqCst);
    let title = title.into();
    let kind = kind.into();
    let total = slots.len() as i32;

    let _ = slint::invoke_from_event_loop(move || {
        let rows: Vec<DownloadTaskRow> = slots.into_iter().map(TaskSlotSpec::into_row).collect();
        with_task_progress(|tp| {
            tp.set_task_title(localization::message(&title));
            tp.set_task_kind(SharedString::from(&kind));
            tp.set_step_text(localization::message(&title));
            tp.set_task_stage(localization::message(&title));
            tp.set_task_state(SharedString::from("Running"));
            tp.set_overall_progress(0.0);
            tp.set_overall_percent_text(SharedString::from("0%"));
            tp.set_progress(0.0);
            tp.set_percent_text(SharedString::from("0%"));
            tp.set_files_text(SharedString::new());
            tp.set_bytes_text(SharedString::new());
            tp.set_speed_text(SharedString::new());
            tp.set_eta_text(SharedString::new());
            tp.set_error_message(SharedString::new());
            tp.set_indeterminate(false);
            tp.set_can_pause(can_pause);
            tp.set_is_paused(false);
            tp.set_is_cancelling(false);
            tp.set_completed_count(0);
            tp.set_total_count(total);
            tp.set_download_items(ModelRc::from(Rc::new(VecModel::from(rows))));
            tp.set_elapsed_seconds(0);
            tp.set_is_finished(false);
            let centered_over_setup = SETUP_WIN.with(|cell| {
                if let Some(setup) = cell.borrow().as_ref().and_then(|w| w.upgrade())
                    && setup.window().is_visible()
                {
                    window_positioning::position_over_parent_before_show(
                        tp.window(),
                        setup.window(),
                        580.0,
                        390.0,
                    );
                    return true;
                }
                false
            });
            if !centered_over_setup {
                MAIN_WIN.with(|cell| {
                    if let Some(main) = cell.borrow().as_ref().and_then(|w| w.upgrade()) {
                        window_positioning::position_over_parent_before_show(
                            tp.window(),
                            main.window(),
                            580.0,
                            390.0,
                        );
                    }
                });
            }
            let _ = tp.show();
        });
    });

    op_id
}

/// Marca todos os slots anteriores a `active_idx` como concluídos (`Done`/`Cached`),
/// atualiza o slot `active_idx` com progresso real e recalcula o progresso global.
pub(super) fn advance_to_slot(
    op_id: u64,
    active_idx: usize,
    status: impl Into<String>,
    progress: f32,
    detail: Option<String>,
    indeterminate: bool,
) {
    let status = status.into();
    let _ = slint::invoke_from_event_loop(move || {
        with_task_progress_op(op_id, |tp| {
            let paused_now = TASK_PAUSED.load(std::sync::atomic::Ordering::Relaxed);
            let items = tp.get_download_items();
            let count = items.row_count();
            if count == 0 {
                return;
            }
            let done_until = active_idx.min(count);
            for idx in 0..done_until {
                if let Some(mut row) = items.row_data(idx)
                    && (row.progress < 1.0 || row.status.as_str() == "Queued")
                {
                    let was_queued = row.status.as_str() == "Queued";
                    row.progress = 1.0;
                    row.status = SharedString::from(if was_queued { "Cached" } else { "Done" });
                    items.set_row_data(idx, row);
                }
            }
            let clamped = if indeterminate {
                0.0
            } else {
                progress.clamp(0.0, 1.0)
            };
            if active_idx < count
                && let Some(mut row) = items.row_data(active_idx)
            {
                row.progress = clamped;
                row.status = if paused_now {
                    SharedString::from("Paused")
                } else if !indeterminate && clamped >= 1.0 {
                    SharedString::from("Done")
                } else if !status.is_empty() {
                    SharedString::from(&status)
                } else {
                    SharedString::from(format!("{:.0}%", clamped * 100.0))
                };
                if let Some(d) = detail {
                    row.bytes_text = SharedString::from(d);
                }
                items.set_row_data(active_idx, row);
            }
            recompute_overall(tp, &items);
        });
    });
}

/// Finaliza a sessão: em caso de sucesso marca todos os slots como concluídos e fecha a janela;
/// em caso de falha/cancelamento mantém a janela aberta com mensagem clara de erro.
pub(super) fn finish_session(op_id: u64, outcome: std::result::Result<(), (bool, String)>) {
    let _ = slint::invoke_from_event_loop(move || {
        with_task_progress_op(op_id, |tp| {
            let items = tp.get_download_items();
            let count = items.row_count();
            match &outcome {
                Ok(()) => {
                    for idx in 0..count {
                        if let Some(mut row) = items.row_data(idx)
                            && row.progress < 1.0
                        {
                            let was_queued = row.status.as_str() == "Queued";
                            row.progress = 1.0;
                            row.status =
                                SharedString::from(if was_queued { "Cached" } else { "Done" });
                            items.set_row_data(idx, row);
                        }
                    }
                    tp.set_completed_count(count as i32);
                    tp.set_overall_progress(1.0);
                    tp.set_overall_percent_text(SharedString::from("100%"));
                    tp.set_task_state(SharedString::from("Completed"));
                    tp.set_error_message(SharedString::new());
                    tp.set_is_paused(false);
                    tp.set_is_cancelling(false);
                    tp.set_is_finished(true);
                    window_sizes::hide(tp.window());
                }
                Err((is_cancelled, msg)) => {
                    let row_status = if *is_cancelled { "Cancelled" } else { "Failed" };
                    for idx in 0..count {
                        if let Some(mut row) = items.row_data(idx) {
                            let st = row.status.as_str();
                            let should_mark = if *is_cancelled {
                                st != "Done" && st != "Cached" && st != "Failed"
                            } else {
                                st != "Done" && st != "Cached" && st != "Queued" && st != "Waiting"
                            };
                            if should_mark {
                                row.status = SharedString::from(row_status);
                                items.set_row_data(idx, row);
                            }
                        }
                    }
                    tp.set_speed_text(SharedString::new());
                    tp.set_task_state(SharedString::from(row_status));
                    tp.set_error_message(SharedString::from(msg.as_str()));
                    tp.set_indeterminate(false);
                    tp.set_is_paused(false);
                    tp.set_is_cancelling(false);
                    tp.set_is_finished(true);
                }
            }
        });
    });
}

fn recompute_overall(tp: &TaskProgressWindow, items: &ModelRc<DownloadTaskRow>) {
    let count = items.row_count();
    if count == 0 {
        return;
    }
    let mut completed = 0i32;
    let mut sum = 0.0f32;
    for idx in 0..count {
        if let Some(row) = items.row_data(idx) {
            let st = row.status.as_str();
            if st == "Done" || st == "Cached" || row.progress >= 1.0 {
                completed += 1;
                sum += 1.0;
            } else {
                sum += row.progress.clamp(0.0, 1.0);
            }
        }
    }
    let overall = (sum / (count as f32)).clamp(0.0, 1.0);
    tp.set_completed_count(completed);
    tp.set_total_count(count as i32);
    tp.set_overall_progress(overall);
    tp.set_overall_percent_text(SharedString::from(format!("{:.0}%", overall * 100.0)));
}
