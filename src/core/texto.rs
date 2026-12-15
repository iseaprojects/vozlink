//! Limpieza y recorte de los textos que entran por la interfaz.

use crate::protocol::{self, MAX_NAME_BYTES, MAX_PIN_BYTES, MAX_REASON_BYTES, MAX_ROOM_NAME_BYTES};

/// Limpia un apodo y lo deja dentro del límite de bytes del protocolo.
pub fn limpiar_nombre(texto: &str, por_defecto: &str) -> String {
    let mut limpio = protocol::limpiar_texto(texto, 24, por_defecto);
    while limpio.len() > MAX_NAME_BYTES {
        limpio.pop();
    }
    let limpio = limpio.trim().to_string();
    if limpio.is_empty() {
        por_defecto.to_string()
    } else {
        limpio
    }
}

pub(crate) fn limpiar_sala(texto: &str) -> String {
    let mut limpio = protocol::limpiar_texto(texto, 40, "Sala de VozLink");
    while limpio.len() > MAX_ROOM_NAME_BYTES {
        limpio.pop();
    }
    let limpio = limpio.trim().to_string();
    if limpio.is_empty() {
        "Sala de VozLink".to_string()
    } else {
        limpio
    }
}

/// Un PIN son sólo dígitos; si el usuario escribe otra cosa se ignora.
pub(crate) fn limpiar_pin(texto: &str) -> String {
    texto
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(MAX_PIN_BYTES.min(12))
        .collect()
}

pub(crate) fn motivo_recortado(texto: &str) -> String {
    let mut limpio: String = texto
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    while limpio.len() > MAX_REASON_BYTES.min(150) {
        limpio.pop();
    }
    if limpio.is_empty() {
        "Sin motivo".to_string()
    } else {
        limpio
    }
}

pub(crate) fn describir_ruta(relay: bool) -> &'static str {
    if relay {
        "relay SDR"
    } else {
        "ruta directa"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limpiar_nombre_respeta_bytes_y_quita_controles() {
        assert_eq!(limpiar_nombre("  Ana   María\n", "Invitado"), "Ana María");
        assert_eq!(limpiar_nombre("   \t", "Invitado"), "Invitado");
        let largo = "ñ".repeat(40);
        let limpio = limpiar_nombre(&largo, "Invitado");
        assert!(limpio.len() <= MAX_NAME_BYTES);
        assert!(!limpio.is_empty());
        let emoji = "🎧".repeat(20);
        let limpio = limpiar_nombre(&emoji, "Invitado");
        assert!(limpio.len() <= MAX_NAME_BYTES);
    }

    #[test]
    fn pin_solo_digitos_y_limitado() {
        assert_eq!(limpiar_pin(" 12ab34 "), "1234");
        assert_eq!(limpiar_pin("1234567890123456"), "123456789012");
        assert_eq!(limpiar_pin("nada"), "");
    }

    #[test]
    fn motivo_recortado_cabe_en_el_protocolo() {
        let largo = "x".repeat(500);
        let m = motivo_recortado(&largo);
        assert!(m.len() <= MAX_REASON_BYTES);
        assert_eq!(motivo_recortado(""), "Sin motivo");
    }
}
