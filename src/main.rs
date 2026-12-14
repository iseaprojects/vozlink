//! VozLink: charlas de voz por la red de Steam, con GameServer anónimo.
//!
//! Este ejecutable abre la ventana; el núcleo, Steam y el audio corren en sus
//! propios hilos (ver `vozlink::core`).

// En release no se muestra la consola de Windows; todo pasa por la ventana y
// por el registro. En depuración se deja abierta para ver pánicos y trazas.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;

fn main() -> eframe::Result {
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VozLink")
            .with_inner_size([1024.0, 760.0])
            .with_min_inner_size([820.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "VozLink",
        opciones,
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
            vozlink::gui::aplicar_estilos(&cc.egui_ctx);
            Ok(Box::new(vozlink::gui::VozLinkApp::new(cc.egui_ctx.clone())))
        }),
    )
}
