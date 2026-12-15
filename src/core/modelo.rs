//! Modelo que lee la interfaz y órdenes que envía al núcleo.
//!
//! No tiene dependencias de hilos ni de canales: es sólo datos.

use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum SteamUi {
    Starting,
    Ready { id: u64, code: String },
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fase {
    Lobby,
    Uniendo,
    EnSala,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rol {
    Anfitrion,
    Invitado,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nivel {
    Info,
    Ok,
    Aviso,
    Error,
}

#[derive(Clone, Debug)]
pub struct LineaRegistro {
    pub nivel: Nivel,
    pub texto: String,
}

#[derive(Clone, Debug)]
pub struct Aviso {
    pub nivel: Nivel,
    pub texto: String,
}

#[derive(Clone, Debug, Default)]
pub struct EnlaceVista {
    pub relay: Option<bool>,
    pub vport: Option<i32>,
    pub ping_ms: Option<u32>,
    pub ping_transporte_ms: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct ParticipanteVista {
    pub id: u32,
    pub nombre: String,
    pub es_anfitrion: bool,
    pub es_yo: bool,
    pub silenciado: bool,
    pub ensordecido: bool,
    pub hablando: bool,
    pub relay: Option<bool>,
    pub vport: Option<i32>,
    /// Mejor RTT conocido: PING/PONG de aplicación o, si no hay, el del transporte.
    pub ping_ms: Option<u32>,
    pub ping_transporte_ms: Option<u32>,
    pub tramas_voz: u64,
    pub steam_id: Option<u64>,
}

/// Copia completa del estado de la aplicación para pintar la interfaz.
#[derive(Clone)]
pub struct AppView {
    pub steam: SteamUi,
    pub fase: Fase,
    /// Hace cuánto se entró en la fase actual.
    pub fase_desde: Instant,
    pub rol: Option<Rol>,
    /// Código del GameServer propio (disponible en cuanto Steam está listo).
    pub codigo_propio: Option<String>,
    /// Código de la sala activa (propio si somos anfitriones, objetivo si no).
    pub codigo_sala: Option<String>,
    pub host_steam_id: Option<u64>,
    pub mi_steam_id: Option<u64>,
    pub mi_id: Option<u32>,
    pub id_anfitrion: u32,
    pub nombre_sala: String,
    /// El anfitrión configuró un PIN para esta sala.
    pub sala_con_pin: bool,
    pub participantes: Vec<ParticipanteVista>,
    /// SteamID de los invitados bloqueados por este anfitrión.
    pub bloqueados: Vec<u64>,
    pub aviso: Option<Aviso>,
    pub registro: Vec<LineaRegistro>,
    /// Enlace del invitado con el anfitrión.
    pub enlace_propio: Option<EnlaceVista>,
    pub hablando_yo: bool,
    /// Tramas descartadas por el jitter buffer (acumulado de la sesión).
    pub descartes_buffer: u64,
}

impl AppView {
    pub(crate) fn inicial() -> Self {
        Self {
            steam: SteamUi::Starting,
            fase: Fase::Lobby,
            fase_desde: Instant::now(),
            rol: None,
            codigo_propio: None,
            codigo_sala: None,
            host_steam_id: None,
            mi_steam_id: None,
            mi_id: None,
            id_anfitrion: 1,
            nombre_sala: String::new(),
            sala_con_pin: false,
            participantes: Vec::new(),
            bloqueados: Vec::new(),
            aviso: None,
            registro: Vec::new(),
            enlace_propio: None,
            hablando_yo: false,
            descartes_buffer: 0,
        }
    }
}

/// Órdenes de la interfaz al núcleo.
#[derive(Debug, Clone)]
pub enum CoreCmd {
    /// Crear una sala como anfitrión.
    CrearSala {
        nombre: String,
        sala: String,
        pin: String,
    },
    /// Entrar en la sala de otro proceso.
    UnirseSala {
        nombre: String,
        codigo: String,
        pin: String,
        forzar_relay: bool,
    },
    SalirDeSala,
    Expulsar {
        id: u32,
    },
    Bloquear {
        id: u32,
    },
    Desbloquear {
        steam_id: u64,
    },
    CambiarSilencio(bool),
    CambiarSordera(bool),
    /// Ganancia lineal del micrófono (1.0 = 0 dB).
    AjustarGananciaMicro(f32),
    AjustarVolumenGeneral(f32),
    /// Umbral de puerta en RMS lineal.
    AjustarPuertaRuido(f32),
    AjustarVolumenPeer {
        id: u32,
        volumen: f32,
    },
    ElegirMicrofono(Option<String>),
    ElegirAltavoz(Option<String>),
    RefrescarDispositivos,
    DescartarAviso,
    LimpiarRegistro,
    Apagar,
}
