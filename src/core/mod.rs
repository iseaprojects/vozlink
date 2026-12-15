//! Núcleo de VozLink.
//!
//! * [`modelo`]: datos que cruzan la interfaz (`AppView`, `CoreCmd`…).
//! * [`estado`]: máquina de estados pura de la sala (sin hilos ni canales).
//! * [`nucleo`]: hilo envoltorio que drena efectos y publica la vista.
//! * [`texto`]: limpieza y recorte de textos de entrada.
//!
//! La máquina de estados no posee la API de Steam ni los streams de audio:
//! devuelve `SteamCmd`/`AudioCmd` en sus colas y el envoltorio los ejecuta.
//! Por eso puede probarse con una red y un audio simulados (ver
//! `estado_pruebas.rs`).

mod estado;
mod modelo;
mod nucleo;
mod texto;

pub use modelo::{
    AppView, Aviso, CoreCmd, EnlaceVista, Fase, LineaRegistro, Nivel, ParticipanteVista, Rol,
    SteamUi,
};
pub use nucleo::{spawn, CoreHandle};
pub use texto::limpiar_nombre;

use std::time::Duration;

/// Cadencia del bucle del núcleo.
pub(crate) const TICK: Duration = Duration::from_millis(10);
/// Tiempo máximo para conectar con el anfitrión (incluye ICE/SDR).
pub const JOIN_TIMEOUT: Duration = Duration::from_secs(15);
/// Tiempo máximo para recibir WELCOME tras conectar.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
/// Tiempo máximo que un anfitrión espera el HELLO de una conexión aceptada.
pub const PENDING_TIMEOUT: Duration = Duration::from_secs(8);
/// Cada cuánto se manda un PING de aplicación para medir el RTT.
pub(crate) const PING_INTERVAL: Duration = Duration::from_secs(2);
/// Cuánto dura un aviso destacado en la interfaz.
pub(crate) const NOTICE_TTL: Duration = Duration::from_secs(10);
/// Cada cuánto se republica la vista aunque no pase nada (indicadores de voz).
pub(crate) const REFRESH_INTERVAL: Duration = Duration::from_millis(80);
/// Líneas máximas del registro.
pub(crate) const MAX_LOG: usize = 400;
/// Lotes máximos de eventos procesados por vuelta para no pasar hambre.
pub(crate) const MAX_LOTE: usize = 512;
/// Conexiones aceptadas que aún no han mandado `HELLO`. Sin tope, alguien
/// podría encolar miles de conexiones mudas durante los 8 s de espera.
pub(crate) const MAX_PENDIENTES: usize = 64;
