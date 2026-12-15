//! Paleta, estilos y widgets reutilizables de la interfaz.

use super::*;
#[cfg(test)]
use crate::core::{LineaRegistro, Nivel};

pub(crate) fn fuerte(tam: f32) -> FontId {
    FontId::new(tam, FontFamily::Proportional)
}

pub(crate) fn mono(tam: f32) -> FontId {
    FontId::new(tam, FontFamily::Monospace)
}

// ============================================================================
// Paleta y estilos
// ============================================================================

#[derive(Clone)]
pub(crate) struct Paleta {
    pub(crate) fondo: Color32,
    pub(crate) barra: Color32,
    pub(crate) tarjeta: Color32,
    pub(crate) borde: Color32,
    pub(crate) texto: Color32,
    pub(crate) tenue: Color32,
    pub(crate) log: Color32,
    pub(crate) acento: Color32,
    pub(crate) acento_fuerte: Color32,
    pub(crate) acento_texto: Color32,
    pub(crate) acento_suave: Color32,
    pub(crate) ok: Color32,
    pub(crate) ok_suave: Color32,
    pub(crate) error: Color32,
    pub(crate) error_fuerte: Color32,
    pub(crate) error_suave: Color32,
    pub(crate) aviso: Color32,
    pub(crate) aviso_suave: Color32,
    pub(crate) relay: Color32,
    pub(crate) campo: Color32,
    pub(crate) apagado: Color32,
    pub(crate) control: Color32,
    pub(crate) sombra: egui::epaint::Shadow,
}

impl Paleta {
    fn oscura() -> Self {
        Self {
            fondo: Color32::from_rgb(0x0D, 0x0F, 0x14),
            barra: Color32::from_rgb(0x11, 0x14, 0x1A),
            tarjeta: Color32::from_rgb(0x17, 0x1B, 0x22),
            borde: Color32::from_rgb(0x2A, 0x30, 0x3B),
            texto: Color32::from_rgb(0xEC, 0xEF, 0xF4),
            tenue: Color32::from_rgb(0x98, 0xA2, 0xB3),
            log: Color32::from_rgb(0xC3, 0xCA, 0xD5),
            acento: Color32::from_rgb(0x58, 0x65, 0xF2),
            acento_fuerte: Color32::from_rgb(0x47, 0x52, 0xC4),
            acento_texto: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            acento_suave: Color32::from_rgb(0x1F, 0x25, 0x47),
            ok: Color32::from_rgb(0x3D, 0xD6, 0x8C),
            ok_suave: Color32::from_rgb(0x12, 0x29, 0x1F),
            error: Color32::from_rgb(0xF2, 0x6D, 0x6D),
            error_fuerte: Color32::from_rgb(0xC6, 0x3B, 0x3F),
            error_suave: Color32::from_rgb(0x2C, 0x16, 0x18),
            aviso: Color32::from_rgb(0xF0, 0xB2, 0x32),
            aviso_suave: Color32::from_rgb(0x2A, 0x22, 0x11),
            relay: Color32::from_rgb(0x6C, 0xB6, 0xF2),
            campo: Color32::from_rgb(0x0F, 0x12, 0x18),
            apagado: Color32::from_rgb(0x1A, 0x1F, 0x27),
            control: Color32::from_rgb(0x1C, 0x22, 0x2B),
            sombra: egui::epaint::Shadow {
                offset: [0, 2],
                blur: 8,
                spread: 0,
                color: Color32::from_black_alpha(100),
            },
        }
    }

    fn visuals(&self) -> egui::Visuals {
        let mut v = egui::Visuals::dark();
        v.panel_fill = self.fondo;
        v.window_fill = self.fondo;
        v.extreme_bg_color = self.campo;
        v.faint_bg_color = self.apagado;
        v.hyperlink_color = self.acento;
        v.window_shadow = self.sombra;
        v.popup_shadow = self.sombra;
        v.override_text_color = None;

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = self.tarjeta;
        w.noninteractive.weak_bg_fill = self.tarjeta;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.borde);
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.texto);
        w.noninteractive.corner_radius = CornerRadius::same(7);

        w.inactive.bg_fill = self.control;
        w.inactive.weak_bg_fill = self.control;
        w.inactive.bg_stroke = Stroke::new(1.0, self.borde);
        w.inactive.fg_stroke = Stroke::new(1.0, self.texto);
        w.inactive.corner_radius = CornerRadius::same(7);

        w.hovered.bg_fill = self.acento_suave;
        w.hovered.weak_bg_fill = self.acento_suave;
        w.hovered.bg_stroke = Stroke::new(1.0, self.acento);
        w.hovered.fg_stroke = Stroke::new(1.0, self.texto);
        w.hovered.corner_radius = CornerRadius::same(7);

        w.active.bg_fill = self.acento_suave;
        w.active.weak_bg_fill = self.acento_suave;
        w.active.bg_stroke = Stroke::new(1.0, self.acento);
        w.active.fg_stroke = Stroke::new(1.0, self.texto);
        w.active.corner_radius = CornerRadius::same(7);

        v.selection.bg_fill = self.acento_suave;
        v.selection.stroke = Stroke::new(1.0, self.acento);

        v
    }
}

pub(crate) fn paleta() -> Paleta {
    Paleta::oscura()
}

fn ajustar_estilo(estilo: &mut egui::Style) {
    estilo.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(24.0, FontFamily::Proportional),
    );
    estilo.text_styles.insert(
        egui::TextStyle::Body,
        FontId::new(13.5, FontFamily::Proportional),
    );
    estilo.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(13.5, FontFamily::Proportional),
    );
    estilo.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    estilo.text_styles.insert(
        egui::TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    estilo.spacing.item_spacing = vec2(12.0, 8.0);
    estilo.spacing.button_padding = vec2(14.0, 7.0);
    estilo.spacing.scroll = egui::style::ScrollStyle::solid();
}

/// Deja preparados los estilos de egui con la paleta oscura de VozLink.
pub fn aplicar_estilos(ctx: &egui::Context) {
    let paleta = paleta();
    let mut estilo = (*ctx.style_of(egui::Theme::Dark)).clone();
    ajustar_estilo(&mut estilo);
    estilo.visuals = paleta.visuals();
    ctx.set_style_of(egui::Theme::Dark, estilo);

    let mut claro = (*ctx.style_of(egui::Theme::Light)).clone();
    ajustar_estilo(&mut claro);
    claro.visuals = egui::Visuals::light();
    ctx.set_style_of(egui::Theme::Light, claro);
}

/// Pide a Windows que pinte la barra de título en oscuro.
#[cfg(windows)]
pub(crate) fn titulo_oscuro(hwnd: isize) {
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            atributo: u32,
            valor: *const core::ffi::c_void,
            tam: u32,
        ) -> i32;
    }

    const MODO_OSCURO: u32 = 20;
    const MODO_OSCURO_ANTIGUO: u32 = 19;

    let valor: i32 = 1;
    let puntero = std::ptr::addr_of!(valor).cast();

    // SAFETY: `hwnd` es la ventana viva de eframe y `puntero` apunta a un
    // `i32` local que dura toda la llamada.
    unsafe {
        if DwmSetWindowAttribute(hwnd, MODO_OSCURO, puntero, 4) != 0 {
            let _ = DwmSetWindowAttribute(hwnd, MODO_OSCURO_ANTIGUO, puntero, 4);
        }
    }
}

// ============================================================================
// Piezas de interfaz
// ============================================================================

/// Tarjeta con borde fino y sombra suave.
pub(crate) fn tarjeta(ui: &mut egui::Ui, p: &Paleta, contenido: impl FnOnce(&mut egui::Ui)) {
    Frame::default()
        .fill(p.tarjeta)
        .stroke(Stroke::new(1.0, p.borde))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .shadow(p.sombra)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 7.0;
            contenido(ui);
        });
}

/// Título, ayuda y separador de una sección dentro de una tarjeta.
pub(crate) fn seccion(ui: &mut egui::Ui, p: &Paleta, titulo: &str, ayuda: &str) {
    ui.label(
        RichText::new(titulo)
            .font(fuerte(15.5))
            .size(15.5)
            .color(p.texto),
    );
    if !ayuda.is_empty() {
        ui.add_space(1.0);
        ui.label(RichText::new(ayuda).size(12.0).color(p.tenue));
    }
    ui.add_space(4.0);
    divisor(ui, p);
    ui.add_space(4.0);
}

/// Separador de 1 px.
pub(crate) fn divisor(ui: &mut egui::Ui, p: &Paleta) {
    let (linea, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(linea, 0.0, p.borde);
}

pub(crate) fn etiqueta_campo(ui: &mut egui::Ui, p: &Paleta, texto: &str) {
    ui.label(
        RichText::new(texto)
            .size(11.5)
            .color(p.tenue)
            .font(fuerte(11.5)),
    );
}

pub(crate) fn campo_texto(ui: &mut egui::Ui, valor: &mut String, pista: &str) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(valor)
            .hint_text(
                RichText::new(pista)
                    .size(13.0)
                    .color(Color32::from_rgb(0x5E, 0x68, 0x79)),
            )
            .desired_width(f32::INFINITY),
    )
}

/// Botón secundario: usa los colores del tema.
pub(crate) fn boton_secundario(ui: &mut egui::Ui, texto: &str) -> bool {
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive.corner_radius = CornerRadius::same(6);
        widgets.hovered.corner_radius = CornerRadius::same(6);
        widgets.active.corner_radius = CornerRadius::same(6);
        ui.add(egui::Button::new(RichText::new(texto).size(12.0)))
    })
    .inner
    .clicked()
}

/// Botón secundario con un color de texto concreto (para acciones suaves).
pub(crate) fn boton_secundario_color(ui: &mut egui::Ui, color: Color32, texto: &str) -> bool {
    ui.scope(|ui| {
        let widgets = &mut ui.style_mut().visuals.widgets;
        for estado in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            estado.fg_stroke = Stroke::new(1.0, color);
            estado.corner_radius = CornerRadius::same(6);
        }
        ui.add(egui::Button::new(
            RichText::new(texto).size(12.0).color(color),
        ))
    })
    .inner
    .clicked()
}

/// Botón principal: relleno de acento y texto claro; gris cuando está deshabilitado.
pub(crate) fn boton_principal(
    ui: &mut egui::Ui,
    p: &Paleta,
    texto: &str,
    habilitado: bool,
    ancho: f32,
) -> bool {
    let tamano = vec2(ancho, 36.0);
    if habilitado {
        ui.scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            for (estado, relleno) in [
                (&mut widgets.inactive, p.acento),
                (&mut widgets.hovered, p.acento_fuerte),
                (&mut widgets.active, p.acento_fuerte),
            ] {
                estado.bg_fill = relleno;
                estado.weak_bg_fill = relleno;
                estado.bg_stroke = Stroke::NONE;
                estado.fg_stroke = Stroke::new(1.0, p.acento_texto);
                estado.corner_radius = CornerRadius::same(8);
            }
            ui.add(
                egui::Button::new(RichText::new(texto).size(13.5).color(p.acento_texto))
                    .min_size(tamano),
            )
        })
        .inner
        .clicked()
    } else {
        ui.add(
            egui::Button::new(RichText::new(texto).size(13.5).color(p.tenue))
                .fill(p.apagado)
                .stroke(Stroke::new(1.0, p.borde))
                .corner_radius(CornerRadius::same(8))
                .min_size(tamano),
        )
        .clicked()
    }
}

/// Botón de acción destructiva (salir, cerrar sala, cancelar).
pub(crate) fn boton_peligro(
    ui: &mut egui::Ui,
    p: &Paleta,
    texto: &str,
    habilitado: bool,
    ancho: f32,
) -> bool {
    let tamano = vec2(ancho, 36.0);
    if habilitado {
        ui.scope(|ui| {
            let widgets = &mut ui.style_mut().visuals.widgets;
            for (estado, relleno) in [
                (&mut widgets.inactive, p.error_fuerte),
                (&mut widgets.hovered, Color32::from_rgb(0xA8, 0x2F, 0x33)),
                (&mut widgets.active, Color32::from_rgb(0xA8, 0x2F, 0x33)),
            ] {
                estado.bg_fill = relleno;
                estado.weak_bg_fill = relleno;
                estado.bg_stroke = Stroke::NONE;
                estado.fg_stroke = Stroke::new(1.0, p.acento_texto);
                estado.corner_radius = CornerRadius::same(8);
            }
            ui.add(
                egui::Button::new(RichText::new(texto).size(13.0).color(p.acento_texto))
                    .min_size(tamano),
            )
        })
        .inner
        .clicked()
    } else {
        false
    }
}

/// Etiqueta redondeada de estado (badges).
pub(crate) fn insignia(ui: &mut egui::Ui, p: &Paleta, texto: &str, color: Color32, fondo: Color32) {
    let _ = p;
    Frame::default()
        .fill(fondo)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(texto)
                    .size(10.5)
                    .color(color)
                    .font(fuerte(10.5)),
            );
        });
}

/// Fila "etiqueta a la izquierda, valor a la derecha".
pub(crate) fn fila_dato(ui: &mut egui::Ui, p: &Paleta, etiqueta: &str, valor: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(etiqueta).size(12.0).color(p.tenue));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(valor).size(12.0).color(p.texto)).truncate());
        });
    });
}

/// Recorta un texto largo a `max` caracteres visibles.
pub(crate) fn recortar(texto: &str, max: usize) -> String {
    let mut salida: String = texto.chars().take(max).collect();
    if texto.chars().count() > max {
        salida.push('…');
    }
    salida
}

/// Color estable derivado del nombre, para el avatar.
pub(crate) fn color_avatar(nombre: &str, p: &Paleta) -> Color32 {
    const COLORES: [Color32; 8] = [
        Color32::from_rgb(0x58, 0x65, 0xF2),
        Color32::from_rgb(0x2E, 0x9E, 0x6E),
        Color32::from_rgb(0xD1, 0x7B, 0x2A),
        Color32::from_rgb(0x8E, 0x54, 0xC9),
        Color32::from_rgb(0x1E, 0x9E, 0xA8),
        Color32::from_rgb(0xC8, 0x4B, 0x7A),
        Color32::from_rgb(0x3B, 0x82, 0xD6),
        Color32::from_rgb(0xA8, 0x8A, 0x2E),
    ];
    let mut hash: u32 = 2_166_136_261;
    for b in nombre.as_bytes() {
        hash ^= u32::from(*b);
        hash = hash.wrapping_mul(16_777_619);
    }
    let _ = p;
    COLORES[(hash as usize) % COLORES.len()]
}

pub(crate) fn iniciales(nombre: &str) -> String {
    let mut partes = nombre.split_whitespace();
    let primera = partes.next().and_then(|s| s.chars().next());
    let segunda = partes.next().and_then(|s| s.chars().next());
    match (primera, segunda) {
        (Some(a), Some(b)) => {
            let mut s = String::new();
            s.extend(a.to_uppercase());
            s.extend(b.to_uppercase());
            s
        }
        (Some(a), None) => a.to_uppercase().collect(),
        _ => "?".to_string(),
    }
}

/// Avatar circular con anillo verde cuando la persona está hablando.
pub(crate) fn avatar(ui: &mut egui::Ui, p: &Paleta, nombre: &str, hablando: bool, tam: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(tam, tam), Sense::hover());
    let centro = rect.center();
    let radio = tam * 0.5;
    let painter = ui.painter();
    if hablando {
        painter.circle_stroke(centro, radio - 1.0, Stroke::new(2.5, p.ok));
        painter.circle_filled(centro, radio - 4.0, color_avatar(nombre, p));
    } else {
        painter.circle_filled(centro, radio - 2.0, color_avatar(nombre, p));
    }
    painter.text(
        centro,
        Align2::CENTER_CENTER,
        iniciales(nombre),
        fuerte((tam * 0.36).max(11.0)),
        Color32::WHITE,
    );
}

/// Medidor de nivel de entrada con marca del umbral de la puerta de ruido.
#[allow(clippy::too_many_arguments)]
pub(crate) fn medidor_nivel(
    ui: &mut egui::Ui,
    p: &Paleta,
    ancho: f32,
    alto: f32,
    nivel: f32,
    umbral: f32,
    abierto: bool,
    silenciado: bool,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ancho, alto), Sense::hover());
    let radio = CornerRadius::same((alto * 0.5).min(6.0) as u8);
    let painter = ui.painter();
    painter.rect_filled(rect, radio, p.campo);
    let nivel = nivel.clamp(0.0, 1.0);
    if !silenciado && nivel > 0.005 {
        let relleno = egui::Rect::from_min_size(
            rect.min + vec2(1.0, 1.0),
            vec2((rect.width() - 2.0) * nivel, rect.height() - 2.0),
        );
        let color = if abierto {
            if nivel > 0.85 {
                p.error
            } else if nivel > 0.65 {
                p.aviso
            } else {
                p.ok
            }
        } else {
            p.tenue
        };
        painter.rect_filled(relleno, radio, color);
    }
    let x = rect.left() + 1.0 + (rect.width() - 2.0) * umbral.clamp(0.0, 1.0);
    painter.line_segment(
        [pos2(x, rect.top() - 2.0), pos2(x, rect.bottom() + 2.0)],
        Stroke::new(2.0, if abierto { p.ok } else { p.aviso }),
    );
    painter.rect_stroke(
        rect,
        radio,
        Stroke::new(1.0, p.borde),
        egui::StrokeKind::Inside,
    );
}

#[cfg(test)]
fn hay_error(registro: &[LineaRegistro]) -> bool {
    registro.iter().any(|l| l.nivel == Nivel::Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recortar_respeta_el_maximo_y_anade_puntos_suspensivos() {
        assert_eq!(recortar("hola", 10), "hola");
        assert_eq!(recortar("hola mundo", 4), "hola…");
        assert_eq!(recortar("ñandú", 3), "ñan…");
    }

    #[test]
    fn iniciales_toma_dos_palabras_o_una() {
        assert_eq!(iniciales("Ana María"), "AM");
        assert_eq!(iniciales("  luis  "), "L");
        assert_eq!(iniciales("   "), "?");
    }

    #[test]
    fn color_avatar_es_estable() {
        let p = paleta();
        assert_eq!(color_avatar("Ana", &p), color_avatar("Ana", &p));
        assert!(hay_error(&[LineaRegistro {
            nivel: Nivel::Error,
            texto: "x".into()
        }]));
    }
}
