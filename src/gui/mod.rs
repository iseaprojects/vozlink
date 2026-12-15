//! Ventana de VozLink, dibujada con `egui` a través de `eframe`.
//!
//! La ventana es oscura, de estilo Discord: cabecera, contenido central con
//! scroll, barra de controles de voz y un panel de registro redimensionable.
//! Este módulo vive en el hilo principal y **sólo pinta**: lee `AppView` y
//! `AudioShared` y manda `CoreCmd` al hilo del núcleo.
//!
//! En Windows se pide además la barra de título oscura (`DwmSetWindowAttribute`)
//! para que el marco no desentone con el fondo.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout,
    Margin, RichText, Sense, Stroke,
};
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::audio::{
    AudioShared, GATE_DB_MAX, GATE_DB_MIN, MIC_GAIN_MAX_DB, MIC_GAIN_MIN_DB, VOLUME_MAX,
};
use crate::core::{
    spawn, AppView, Aviso, CoreCmd, CoreHandle, Fase, Nivel, ParticipanteVista, Rol, SteamUi,
};

mod estilos;
mod vistas;

pub use estilos::aplicar_estilos;
use estilos::{boton_secundario, recortar};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Margen exterior de la columna central.
const MARGEN: f32 = 20.0;
/// Ancho máximo de la columna central.
const ANCHO_MAX: f32 = 1080.0;
/// Por debajo de este ancho las tarjetas pasan a una sola columna.
const ANCHO_COLUMNAS: f32 = 860.0;
/// Cada cuánto se repinta aunque no pase nada (medidores, avisos, spinner).
const REPINTADO: Duration = Duration::from_millis(80);
/// Clave con la que eframe guarda nuestras preferencias.
const CLAVE_PREFERENCIAS: &str = "vozlink-preferencias";

/// Acción destructiva pendiente de confirmar.
#[derive(Clone, Debug)]
enum Confirmacion {
    CerrarSala,
    Expulsar { id: u32, nombre: String },
    Bloquear { id: u32, nombre: String },
}

/// Preferencias que sobreviven entre ejecuciones (las guarda eframe).
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(default)]
struct Preferencias {
    apodo: String,
    sala_nombre: String,
    forzar_relay: bool,
    mostrar_registro: bool,
    volumen_general: Option<f32>,
    ganancia_micro_db: Option<f32>,
    puerta_ruido_db: Option<f32>,
    microfono: Option<String>,
    altavoz: Option<String>,
}

impl Default for Preferencias {
    fn default() -> Self {
        Self {
            apodo: String::new(),
            sala_nombre: String::new(),
            forzar_relay: false,
            mostrar_registro: true,
            volumen_general: None,
            ganancia_micro_db: None,
            puerta_ruido_db: None,
            microfono: None,
            altavoz: None,
        }
    }
}

fn bloquear<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct VozLinkApp {
    core: CoreHandle,
    apodo: String,
    sala_nombre: String,
    pin_crear: String,
    codigo_unir: String,
    pin_unir: String,
    forzar_relay: bool,
    mostrar_registro: bool,
    /// Último texto copiado y cuándo, para el "¡Copiado!" del botón.
    copiado: Option<(String, Instant)>,
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: isize,
    apagado_enviado: bool,
    confirmacion: Option<Confirmacion>,
}

impl VozLinkApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let core = spawn(cc.egui_ctx.clone());
        let prefs: Preferencias = cc
            .storage
            .and_then(|storage| eframe::get_value(storage, CLAVE_PREFERENCIAS))
            .unwrap_or_default();
        let apodo_sistema = std::env::var("USERNAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Invitado".to_string());
        let apodo = if prefs.apodo.trim().is_empty() {
            apodo_sistema
        } else {
            prefs.apodo.clone()
        };

        // Aplica las preferencias de audio guardadas. Los valores no finitos
        // o fuera de rango se recortan al rango que entiende el núcleo.
        if let Some(db) = prefs.ganancia_micro_db.filter(|v| v.is_finite()) {
            let db = db.clamp(MIC_GAIN_MIN_DB, MIC_GAIN_MAX_DB);
            core.enviar(CoreCmd::AjustarGananciaMicro(10f32.powf(db / 20.0)));
        }
        if let Some(db) = prefs.puerta_ruido_db.filter(|v| v.is_finite()) {
            let db = db.clamp(GATE_DB_MIN, GATE_DB_MAX);
            core.enviar(CoreCmd::AjustarPuertaRuido(10f32.powf(db / 20.0)));
        }
        if let Some(volumen) = prefs.volumen_general.filter(|v| v.is_finite()) {
            core.enviar(CoreCmd::AjustarVolumenGeneral(
                volumen.clamp(0.0, VOLUME_MAX),
            ));
        }
        if let Some(microfono) = prefs.microfono.as_deref().filter(|s| !s.is_empty()) {
            core.enviar(CoreCmd::ElegirMicrofono(Some(microfono.to_string())));
        }
        if let Some(altavoz) = prefs.altavoz.as_deref().filter(|s| !s.is_empty()) {
            core.enviar(CoreCmd::ElegirAltavoz(Some(altavoz.to_string())));
        }

        Self {
            core,
            apodo: recortar(apodo.trim(), 24),
            sala_nombre: recortar(prefs.sala_nombre.trim(), 40),
            pin_crear: String::new(),
            codigo_unir: String::new(),
            pin_unir: String::new(),
            forzar_relay: prefs.forzar_relay,
            mostrar_registro: prefs.mostrar_registro,
            copiado: None,
            hwnd: 0,
            apagado_enviado: false,
            confirmacion: None,
        }
    }

    fn apodo_efectivo(&self) -> String {
        let limpio = self.apodo.trim();
        if limpio.is_empty() {
            "Invitado".to_string()
        } else {
            limpio.to_string()
        }
    }

    fn copiar(&mut self, ctx: &egui::Context, texto: &str) {
        ctx.copy_text(texto.to_string());
        self.copiado = Some((texto.to_string(), Instant::now()));
    }

    fn boton_copiar(&mut self, ui: &mut egui::Ui, texto: &str) -> bool {
        let reciente = self.copiado.as_ref().is_some_and(|(t, cuando)| {
            t == texto && cuando.elapsed() < Duration::from_millis(1600)
        });
        let etiqueta = if reciente { "¡Copiado!" } else { "Copiar" };
        if boton_secundario(ui, etiqueta) {
            let ctx = ui.ctx().clone();
            self.copiar(&ctx, texto);
            true
        } else {
            false
        }
    }
}

impl Drop for VozLinkApp {
    fn drop(&mut self) {
        if !self.apagado_enviado {
            self.apagado_enviado = true;
            self.core.enviar(CoreCmd::Apagar);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct AlmacenEnMemoria(HashMap<String, String>);

    impl eframe::Storage for AlmacenEnMemoria {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_string(), value);
        }

        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn las_preferencias_por_defecto_son_sensatas() {
        let prefs = Preferencias::default();
        assert!(prefs.mostrar_registro);
        assert!(!prefs.forzar_relay);
        assert!(prefs.apodo.is_empty());
        assert!(prefs.volumen_general.is_none());
    }

    #[test]
    fn las_preferencias_van_y_vuelven_por_eframe() {
        let mut almacen = AlmacenEnMemoria::default();
        let prefs = Preferencias {
            apodo: "Ana".into(),
            sala_nombre: "Noche de partida".into(),
            forzar_relay: true,
            mostrar_registro: false,
            volumen_general: Some(0.8),
            ganancia_micro_db: Some(3.5),
            puerta_ruido_db: Some(-30.0),
            microfono: Some("Micrófono".into()),
            altavoz: Some("Altavoz".into()),
        };
        eframe::set_value(&mut almacen, CLAVE_PREFERENCIAS, &prefs);
        let leidas: Preferencias =
            eframe::get_value(&almacen, CLAVE_PREFERENCIAS).expect("preferencias");
        assert_eq!(leidas.apodo, "Ana");
        assert_eq!(leidas.sala_nombre, "Noche de partida");
        assert!(leidas.forzar_relay);
        assert!(!leidas.mostrar_registro);
        assert_eq!(leidas.volumen_general, Some(0.8));
        assert_eq!(leidas.ganancia_micro_db, Some(3.5));
        assert_eq!(leidas.puerta_ruido_db, Some(-30.0));
        assert_eq!(leidas.microfono.as_deref(), Some("Micrófono"));
        assert_eq!(leidas.altavoz.as_deref(), Some("Altavoz"));
    }
}
