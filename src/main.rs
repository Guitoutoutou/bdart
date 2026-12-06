#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod print;
mod sound;

// ---------------------------------------------------------------- Windows / bureau

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    use eframe::egui;

    let args: Vec<String> = std::env::args().collect();
    let screenshot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Atelier — dessin")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([900.0, 560.0]);

    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };

    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }

    eframe::run_native(
        "Atelier",
        options,
        Box::new(move |cc| Ok(Box::new(app::AtelierApp::new(cc, screenshot)))),
    )
}

// ---------------------------------------------------------------- navigateur (WebAssembly)

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;

    eframe::WebLogger::init(log::LevelFilter::Info).ok();

    wasm_bindgen_futures::spawn_local(async {
        let document = web_sys::window()
            .expect("pas de fenêtre")
            .document()
            .expect("pas de document");
        let canvas = document
            .get_element_by_id("atelier_canvas")
            .expect("élément atelier_canvas introuvable")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("atelier_canvas n'est pas un <canvas>");

        let result = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| Ok(Box::new(app::AtelierApp::new(cc, None)))),
            )
            .await;

        if let Some(loading) = document.get_element_by_id("chargement") {
            match result {
                Ok(_) => loading.remove(),
                Err(e) => {
                    loading.set_inner_html(
                        "<p>Atelier ne peut pas démarrer dans ce navigateur (WebGL requis).</p>",
                    );
                    log::error!("démarrage impossible : {e:?}");
                }
            }
        }
    });
}
