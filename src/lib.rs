mod service;
mod store;
mod ui;

use std::path::PathBuf;

#[cfg(not(target_os = "android"))]
pub fn desktop() -> eframe::Result {
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Cerca");
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([880.0, 670.0])
            .with_min_inner_size([350.0, 480.0])
            .with_icon(ui::icon()),
        ..Default::default()
    };
    run(opts, dir)
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    let Ok(_activity) = robius_android_env::bind(&app) else {
        return;
    };
    let Some(dir) = app.internal_data_path() else {
        return;
    };
    let opts = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let _ = run(opts, dir.join("recepcion"));
}

fn run(opts: eframe::NativeOptions, dir: PathBuf) -> eframe::Result {
    #[cfg(target_os = "android")]
    let activity = opts.android_app.clone();
    eframe::run_native(
        "Cerca",
        opts,
        Box::new(move |cc| {
            let app = ui::Cerca::new(cc, dir);
            #[cfg(target_os = "android")]
            let app = app.with_activity(activity);
            Ok(Box::new(app))
        }),
    )
}
