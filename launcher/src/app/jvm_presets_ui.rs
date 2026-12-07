use crate::app::{
    DropdownOption, EditInstanceWindow, JvmPresetItem, ManageJvmPresetsWindow, SettingsWindow,
};
use crab_launcher::core::java::runtime::JavaRuntime;
use crab_launcher::core::jvm_presets::{JvmPreset, JvmPresetStore};
use slint::{ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// Resolve a versão major do Java efetivamente selecionado sem bloquear a thread da UI.
pub(super) fn resolve_effective_java_major(
    manual_path: Option<&str>,
    runtimes: &[JavaRuntime],
) -> Option<u32> {
    if let Some(p) = manual_path.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(rt) = runtimes.iter().find(|r| r.path.to_string_lossy() == p) {
            return Some(rt.major_version);
        }
        let lower = p.to_ascii_lowercase();
        for (needle, major) in [
            ("jdk-21", 21),
            ("java-21", 21),
            ("temurin-21", 21),
            ("jdk-17", 17),
            ("java-17", 17),
            ("temurin-17", 17),
            ("jdk-16", 16),
            ("java-16", 16),
            ("jdk-11", 11),
            ("java-11", 11),
            ("jdk1.8", 8),
            ("jre8", 8),
            ("java-8", 8),
            ("java8", 8),
            ("jdk1.7", 7),
            ("jre7", 7),
            ("java-7", 7),
            ("java7", 7),
            ("jdk1.6", 6),
            ("jre6", 6),
            ("java-6", 6),
        ] {
            if lower.contains(needle) {
                return Some(major);
            }
        }
        return None;
    }
    runtimes.first().map(|r| r.major_version)
}

/// Constrói as opções do dropdown de presets JVM com indicação visual de compatibilidade.
pub(super) fn build_jvm_preset_dropdown_options(
    store: &JvmPresetStore,
    java_major: Option<u32>,
) -> Vec<DropdownOption> {
    let mut opts = Vec::with_capacity(store.all().len() + 1);
    opts.push(DropdownOption {
        id: SharedString::new(),
        label: SharedString::from("Custom"),
        detail: SharedString::from("Manual JVM arguments"),
        enabled: true,
        icon: slint::Image::default(),
        has_icon: false,
    });
    for p in store.all() {
        let compat = p.is_compatible_with_java(java_major);
        let range = p.java_range_label();
        let detail = if compat {
            range
        } else {
            format!("{range} · Incompatible")
        };
        opts.push(DropdownOption {
            id: SharedString::from(&p.id),
            label: SharedString::from(&p.name),
            detail: SharedString::from(detail),
            enabled: compat,
            icon: slint::Image::default(),
            has_icon: false,
        });
    }
    opts
}

pub(super) fn resolve_preset_selection_display(
    store: &JvmPresetStore,
    preset_id: Option<&str>,
    jvm_args: &str,
    use_default: bool,
) -> (String, String) {
    if let Some(id) = preset_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(p) = store.find_by_id(id) {
            return (p.id.clone(), p.name.clone());
        }
    }
    if use_default && jvm_args.trim().is_empty() {
        if let Some(p) = store.find_by_id("builtin-default") {
            return (p.id.clone(), p.name.clone());
        }
    }
    (String::new(), "Custom".to_string())
}

/// Indica se o usuário possui argumentos personalizados que não correspondem a nenhum preset atual.
pub(super) fn has_custom_unmatched_args(
    store: &JvmPresetStore,
    current_preset_id: &str,
    current_args: &str,
) -> bool {
    let trimmed = current_args.trim();
    if trimmed.is_empty() {
        return false;
    }
    if !current_preset_id.trim().is_empty() {
        if let Some(p) = store.find_by_id(current_preset_id.trim()) {
            if p.jvm_args.trim() == trimmed {
                return false;
            }
        }
    }
    !store.all().iter().any(|p| p.jvm_args.trim() == trimmed)
}

pub(super) fn populate_manage_presets_window(
    win: &ManageJvmPresetsWindow,
    store: &JvmPresetStore,
    java_major: Option<u32>,
    select_id: Option<&str>,
) {
    let all = store.all();
    let items: Vec<JvmPresetItem> = all
        .iter()
        .map(|p| JvmPresetItem {
            id: SharedString::from(&p.id),
            name: SharedString::from(&p.name),
            description: SharedString::from(p.description.as_deref().unwrap_or("")),
            min_java: SharedString::from(p.min_java.map(|v| v.to_string()).unwrap_or_default()),
            max_java: SharedString::from(p.max_java.map(|v| v.to_string()).unwrap_or_default()),
            java_range: SharedString::from(p.java_range_label()),
            jvm_args: SharedString::from(&p.jvm_args),
            is_builtin: p.builtin,
            is_compatible: p.is_compatible_with_java(java_major),
        })
        .collect();
    let has_custom = all.iter().any(|p| !p.builtin);
    win.set_presets(ModelRc::from(Rc::new(VecModel::from(items))));
    win.set_has_custom_presets(has_custom);
    win.set_active_java_label(SharedString::from(
        java_major
            .map(|m| format!("Java {m}"))
            .unwrap_or_else(|| "Automatic".to_string()),
    ));

    let chosen_id = select_id
        .map(str::to_string)
        .filter(|id| all.iter().any(|p| p.id == *id))
        .or_else(|| {
            let cur = win.get_selected_id().to_string();
            if all.iter().any(|p| p.id == cur) {
                Some(cur)
            } else {
                all.first().map(|p| p.id.clone())
            }
        });

    if let Some(id) = chosen_id {
        if let Some(p) = all.iter().find(|p| p.id == id) {
            apply_preset_to_editor(win, p);
        }
    } else {
        win.set_selected_id(SharedString::new());
        win.set_selected_is_builtin(false);
        win.set_is_creating_new(false);
    }
}

pub(super) fn apply_preset_to_editor(win: &ManageJvmPresetsWindow, p: &JvmPreset) {
    win.set_is_creating_new(false);
    win.set_selected_id(SharedString::from(&p.id));
    win.set_selected_is_builtin(p.builtin);
    win.set_selected_java_range(SharedString::from(p.java_range_label()));
    win.set_edit_name(SharedString::from(&p.name));
    win.set_edit_description(SharedString::from(p.description.as_deref().unwrap_or("")));
    win.set_edit_min_java(SharedString::from(
        p.min_java.map(|v| v.to_string()).unwrap_or_default(),
    ));
    win.set_edit_max_java(SharedString::from(
        p.max_java.map(|v| v.to_string()).unwrap_or_default(),
    ));
    win.set_edit_jvm_args(SharedString::from(&p.jvm_args));
}

pub(super) fn sync_settings_preset_dropdown(
    win: &SettingsWindow,
    store: &JvmPresetStore,
    runtimes: &[JavaRuntime],
) {
    let manual = (!win.get_java_auto_select())
        .then(|| win.get_java_manual_path().to_string())
        .filter(|s| !s.trim().is_empty());
    let java_major = resolve_effective_java_major(manual.as_deref(), runtimes);
    let opts = build_jvm_preset_dropdown_options(store, java_major);
    win.set_jvm_preset_options(ModelRc::from(Rc::new(VecModel::from(opts))));

    let cur_id = win.get_jvm_preset_id().to_string();
    let cur_args = win.get_jvm_args().to_string();
    let (id, label) = resolve_preset_selection_display(
        store,
        (!cur_id.is_empty()).then_some(cur_id.as_str()),
        &cur_args,
        win.get_use_default_jvm_args(),
    );
    win.set_jvm_preset_id(SharedString::from(id));
    win.set_jvm_preset_label(SharedString::from(label));
}

pub(super) fn sync_edit_preset_dropdown(
    win: &EditInstanceWindow,
    store: &JvmPresetStore,
    runtimes: &[JavaRuntime],
    global_manual_java: Option<&str>,
) {
    let manual = if win.get_override_java() {
        let p = win.get_java_path().to_string();
        (!p.trim().is_empty()).then_some(p)
    } else {
        global_manual_java.map(str::to_string)
    };
    let java_major = resolve_effective_java_major(manual.as_deref(), runtimes);
    let opts = build_jvm_preset_dropdown_options(store, java_major);
    win.set_jvm_preset_options(ModelRc::from(Rc::new(VecModel::from(opts))));

    let cur_id = win.get_jvm_preset_id().to_string();
    let cur_args = win.get_jvm_args().to_string();
    let (id, label) = resolve_preset_selection_display(
        store,
        (!cur_id.is_empty()).then_some(cur_id.as_str()),
        &cur_args,
        win.get_use_default_jvm_args(),
    );
    win.set_jvm_preset_id(SharedString::from(id));
    win.set_jvm_preset_label(SharedString::from(label));
}

pub(super) fn parse_optional_java_major(
    raw: &str,
    field_name: &str,
) -> Result<Option<u32>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let val: u32 = trimmed.parse().map_err(|_| {
        format!("Invalid {field_name}: must be a positive integer (e.g. 8, 17, 21).")
    })?;
    if !(6..=99).contains(&val) {
        return Err(format!("{field_name} must be between 6 and 99."));
    }
    Ok(Some(val))
}
