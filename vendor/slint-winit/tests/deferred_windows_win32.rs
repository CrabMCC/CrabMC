// SPDX-License-Identifier: GPL-3.0-only

#[cfg(target_os = "windows")]
fn main() {
    use i_slint_backend_winit::WinitWindowAccessor;
    use slint::ComponentHandle;

    slint::slint! {
        #[edition = "1.19"]
        export component App inherits Window {}
    }

    let backend = i_slint_backend_winit::Backend::builder()
        .with_renderer_name("software")
        .build()
        .unwrap();
    slint::platform::set_platform(Box::new(backend)).unwrap();
    let main = App::new().unwrap();
    let dialog = App::new().unwrap();
    main.show().unwrap();
    dialog.window().set_size(slint::LogicalSize::new(420., 320.));
    slint::spawn_local(async move {
        main.window().winit_window().await.unwrap();
        assert!(dialog.window().with_winit_window(|_| ()).is_none());
        dialog.show().unwrap();
        assert!(dialog.window().winit_window().await.unwrap().is_visible() == Some(true));
        slint::quit_event_loop().unwrap();
    })
    .unwrap();
    slint::run_event_loop_until_quit().unwrap();
}

#[cfg(not(target_os = "windows"))]
fn main() {}
