//! Steam embebido: GameServer anónimo + transporte SDR (`ISteamNetworkingSockets`).
//!
//! ## Cómo funciona SteamAPI aquí
//!
//! 1. `steam_api64.dll` (enlazada al compilar) carga el cliente embebido de
//!    Valve (`steamclient64.dll` + `tier0_s64.dll` + `vstdlib_s64.dll`).
//! 2. `Server::init(..., NoAuthentication, ...)` crea un **GameServer** en el
//!    AppID 480 ("Spacewar"). Con `log_on_anonymous()` Valve asigna al proceso
//!    un SteamID de tipo `AnonGameServer`: no hace falta cuenta, ni Steam
//!    abierto, ni puertos abiertos en el router.
//! 3. La API moderna `ISteamNetworkingSockets` (SDR) conecta dos procesos por
//!    su SteamID. Steam negocia UDP directo (P2P/ICE) y, si no puede, usa su
//!    red de relays. El tráfico va cifrado y autenticado por Steam.
//! 4. `IP_AllowWithoutAuth = 1` es imprescindible entre dos GameServer
//!    anónimos: sin ese ajuste Steam pide un ticket que ninguno tiene y las
//!    conexiones se quedan en «conectando».
//!
//! Este hilo es el **único dueño** de la API de Steam. La interfaz y el núcleo
//! le hablan por canales (`SteamCmd` / `SteamEvent`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::net::Ipv4Addr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use steamworks::networking_types::{NetworkingConfigEntry, NetworkingConfigValue};
use steamworks::{Callback, Server, ServerMode};
use steamworks_sys as sys;

use crate::steam_bootstrap::APP_ID;

/// Puerto virtual que prefiere la ruta directa (ICE activado).
pub const VPORT_DIRECTO: i32 = 0;
/// Puerto virtual que sólo admite relay de Valve (ICE desactivado).
pub const VPORT_RELAY: i32 = 1;

/// Intervalo del bucle de callbacks. 2 ms mantiene la latencia añadida baja.
const PUMP_INTERVAL: Duration = Duration::from_millis(2);
/// Tiempo máximo de espera del logon anónimo antes de avisar.
const LOGON_TIMEOUT: Duration = Duration::from_secs(40);
const PING_INTERVAL: Duration = Duration::from_millis(2000);
const INFO_INTERVAL: Duration = Duration::from_millis(2000);
const RELAY_INTERVAL: Duration = Duration::from_secs(10);
const MAX_RELIABLE_QUEUE: usize = 1024 * 1024;

const CONNECTANDO: i32 = 1;
const CONECTADO: i32 = 3;
const CERRADO_POR_PEER: i32 = 4;
const PROBLEMA_LOCAL: i32 = 5;

/// Motivos de cierre propios (Steam reserva 1000+ para la aplicación).
pub const REASON_LEFT: i32 = 1000;
pub const REASON_KICKED: i32 = 1001;
pub const REASON_BLOCKED: i32 = 1002;
pub const REASON_ROOM_CLOSED: i32 = 1003;

/// Sonda interna de latencia del transporte: `[0x00][1 ping | 2 pong][token u64]`.
/// La aplicación siempre empieza por `b"VZ"`, así que no hay colisión.
const PROBE_PING: u8 = 1;
const PROBE_PONG: u8 = 2;

/// Órdenes del núcleo al hilo de Steam.
#[derive(Debug, Clone)]
pub enum SteamCmd {
    /// Abrir una conexión P2P con el anfitrión.
    Connect { peer: u64, relay_only: bool },
    /// Cerrar todas las conexiones con un peer (no genera `PeerDisconnected`).
    DisconnectPeer { peer: u64, reason: i32, flush: bool },
    /// Cerrar todas las conexiones (al salir de la sala o cerrar la aplicación).
    CloseAll { reason: i32, flush: bool },
    /// Enviar un mensaje de aplicación; `reliable` para control, no para audio.
    Send {
        peer: u64,
        data: Vec<u8>,
        reliable: bool,
    },
    /// Ignorar conexiones entrantes de ese SteamID (bloqueo de sala).
    SetBlocked { peer: u64, blocked: bool },
    /// Terminar el hilo.
    Shutdown,
}

/// Eventos del hilo de Steam al núcleo.
#[derive(Debug, Clone)]
pub enum SteamEvent {
    /// Logon anónimo completado: ya tenemos SteamID de GameServer.
    LoggedOn { id: u64 },
    /// El logon aún no ha terminado; se sigue reintentando.
    LogonFailed(String),
    /// No se pudo ni arrancar Steamworks.
    Fatal(String),
    /// Línea informativa para el registro.
    Log(String),
    /// Conexión SDR establecida con un peer.
    PeerConnected { peer: u64, relay: bool, vport: i32 },
    /// La conexión activa con un peer se cerró.
    PeerDisconnected { peer: u64, reason: i32 },
    /// Mensaje de aplicación recibido.
    Message { peer: u64, data: Vec<u8> },
    /// Ruta, puerto virtual o ping de la conexión activa con un peer.
    Link {
        peer: u64,
        relay: bool,
        vport: i32,
        ping_ms: Option<u32>,
    },
}

/// Pide al sistema un puerto UDP libre y lo suelta enseguida.
///
/// `Server::init` abre un socket UDP para las consultas del servidor. Dos
/// instancias en el mismo PC chocarían si usaran el mismo puerto.
fn free_udp_port() -> io::Result<u16> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    Ok(socket.local_addr()?.port())
}

// ============================================================================
// Callback nativo de cambios de conexión
// ============================================================================

/// Envoltorio del callback nativo de Steam para conservar `m_nFlags` y el
/// resto de campos que el wrapper seguro no expone.
pub struct ConnectionChanged(pub sys::SteamNetConnectionStatusChangedCallback_t);

// SAFETY: la estructura nativa contiene sólo enteros, enums y textos en línea.
unsafe impl Send for ConnectionChanged {}

impl ConnectionChanged {
    fn info(&self) -> sys::SteamNetConnectionInfo_t {
        // La estructura viene empaquetada; se copia sin tomar referencias.
        unsafe { std::ptr::addr_of!(self.0.m_info).read_unaligned() }
    }

    /// SteamID del otro extremo, si la identidad es de tipo Steam.
    fn peer(&self) -> Option<u64> {
        let info = self.info();
        let ident = &raw const info.m_identityRemote;
        // SAFETY: puntero válido a un campo de una copia local.
        let tipo: sys::ESteamNetworkingIdentityType =
            unsafe { std::ptr::addr_of!((*ident).m_eType).read_unaligned() };
        if tipo != sys::ESteamNetworkingIdentityType::k_ESteamNetworkingIdentityType_SteamID {
            return None;
        }
        // SAFETY: la unión contiene el SteamID de 64 bits en la variante SteamID.
        let valor =
            unsafe { std::ptr::addr_of!((*ident).__bindgen_anon_1.m_steamID64).read_unaligned() };
        (valor != 0).then_some(valor)
    }
}

unsafe impl Callback for ConnectionChanged {
    const ID: i32 = <steamworks::networking_types::NetConnectionStatusChanged as Callback>::ID;

    unsafe fn from_raw(raw: *mut std::ffi::c_void) -> Self {
        Self(
            raw.cast::<sys::SteamNetConnectionStatusChangedCallback_t>()
                .read_unaligned(),
        )
    }
}

// ============================================================================
// Transporte SDR
// ============================================================================

struct Conexion {
    peer: u64,
    vport: i32,
    estado: i32,
    notificada: bool,
    relay: bool,
    pop: Option<String>,
    ping_ms: Option<u32>,
    ping_enviado: Option<(u64, Instant)>,
    ultimo_link: Option<(bool, i32, Option<u32>)>,
}

struct Transport {
    sockets: *mut sys::ISteamNetworkingSockets,
    utils: *mut sys::ISteamNetworkingUtils,
    evt_tx: Sender<SteamEvent>,
    me: u64,
    /// Escuchas abiertas (siempre ambas: directa y relay).
    escuchas: HashMap<sys::HSteamListenSocket, i32>,
    /// Conexiones vivas por handle.
    conexiones: HashMap<sys::HSteamNetConnection, Conexion>,
    /// Handle activo por peer (el que se usa para enviar y recibir).
    activas: HashMap<u64, sys::HSteamNetConnection>,
    bloqueados: HashSet<u64>,
    /// Mensajes fiables que no cupieron en el buffer de Steam.
    cola: HashMap<sys::HSteamNetConnection, VecDeque<Vec<u8>>>,
    ultimo_ping: Instant,
    ultima_info: Instant,
    ultimo_relay: Instant,
    ultimo_error: Instant,
    relay_estado: Option<i32>,
    arranque: Instant,
}

impl Transport {
    fn nuevo(
        evt_tx: Sender<SteamEvent>,
        me: u64,
        sockets: *mut sys::ISteamNetworkingSockets,
        utils: *mut sys::ISteamNetworkingUtils,
    ) -> Self {
        let ahora = Instant::now();
        Self {
            sockets,
            utils,
            evt_tx,
            me,
            escuchas: HashMap::new(),
            conexiones: HashMap::new(),
            activas: HashMap::new(),
            bloqueados: HashSet::new(),
            cola: HashMap::new(),
            ultimo_ping: ahora - PING_INTERVAL,
            ultima_info: ahora - INFO_INTERVAL,
            ultimo_relay: ahora - RELAY_INTERVAL,
            ultimo_error: ahora - Duration::from_secs(10),
            relay_estado: None,
            arranque: ahora,
        }
    }

    fn log(&self, texto: impl Into<String>) {
        let _ = self.evt_tx.send(SteamEvent::Log(texto.into()));
    }

    fn avisar_error_envio(&mut self, bytes: usize, codigo: i32) {
        if self.ultimo_error.elapsed() > Duration::from_secs(5) {
            self.ultimo_error = Instant::now();
            self.log(format!(
                "[Steam] Steam descartó un paquete de {bytes} bytes (código {codigo})."
            ));
        }
    }

    // --- Preparación de la red ------------------------------------------------

    fn preparar_red(&mut self) {
        if self.sockets.is_null() {
            self.log("[Steam] La interfaz de red de Steam no está disponible.");
            return;
        }

        // Sin esto Steam exige ticket a cada peer y dos GameServer anónimos se
        // quedan en «conectando» para siempre.
        let ok = unsafe {
            sys::SteamAPI_ISteamNetworkingUtils_SetGlobalConfigValueInt32(
                self.utils,
                sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_IP_AllowWithoutAuth,
                1,
            )
        };
        if !ok {
            self.log("[Steam] No se pudo permitir tráfico sin autenticación.");
        }

        // La voz ocupa muy poco ancho de banda; 1 MiB/s por conexión y buffers
        // de 256 KiB van sobrados y evitan los 256 KiB/s de Valve si el
        // anfitrión reenvía a varios invitados.
        const RITMO: i32 = 1024 * 1024;
        for (clave, valor) in [
            (
                sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_SendBufferSize,
                256 * 1024,
            ),
            (
                sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_RecvBufferSize,
                256 * 1024,
            ),
            (
                sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_SendRateMin,
                RITMO,
            ),
            (
                sys::ESteamNetworkingConfigValue::k_ESteamNetworkingConfig_SendRateMax,
                RITMO,
            ),
        ] {
            let aplicado = unsafe {
                sys::SteamAPI_ISteamNetworkingUtils_SetGlobalConfigValueInt32(
                    self.utils, clave, valor,
                )
            };
            if !aplicado {
                self.log(format!(
                    "[Steam] No se pudo aplicar un ajuste de red ({clave:?})."
                ));
            }
        }

        unsafe { sys::SteamAPI_ISteamNetworkingUtils_InitRelayNetworkAccess(self.utils) };
        let auth =
            unsafe { sys::SteamAPI_ISteamNetworkingSockets_InitAuthentication(self.sockets) };
        self.refrescar_relay(true);
        self.log(format!(
            "[Steam] Autenticación de conexiones: {}.",
            texto_disponibilidad(auth as i32)
        ));

        self.abrir_escuchas();
    }

    /// Abre los dos puertos virtuales de escucha (directo y relay).
    fn abrir_escuchas(&mut self) {
        for (vport, ice) in [(VPORT_DIRECTO, 3), (VPORT_RELAY, 0)] {
            let opcion: sys::SteamNetworkingConfigValue_t =
                NetworkingConfigEntry::new_int32(NetworkingConfigValue::P2PTransportICEEnable, ice)
                    .into();
            let handle = unsafe {
                sys::SteamAPI_ISteamNetworkingSockets_CreateListenSocketP2P(
                    self.sockets,
                    vport,
                    1,
                    &opcion,
                )
            };
            if handle == sys::k_HSteamListenSocket_Invalid {
                self.log(format!(
                    "[Steam] No se pudo abrir el puerto virtual {vport} de escucha."
                ));
                continue;
            }
            self.escuchas.insert(handle, vport);
        }
        if !self.escuchas.is_empty() {
            self.log("[Steam] Escucha P2P abierta (puertos virtuales 0 y 1).");
        }
    }

    fn refrescar_relay(&mut self, forzar_log: bool) {
        let mut detalles: sys::SteamRelayNetworkStatus_t = unsafe { std::mem::zeroed() };
        let estado = unsafe {
            sys::SteamAPI_ISteamNetworkingUtils_GetRelayNetworkStatus(self.utils, &mut detalles)
        } as i32;
        if forzar_log || self.relay_estado != Some(estado) {
            self.relay_estado = Some(estado);
            let texto = texto_disponibilidad(estado);
            self.log(format!("[Steam] Red de relays (SDR): {texto}."));
        }
    }

    // --- Conexiones ------------------------------------------------------------

    fn conectar(&mut self, peer: u64, relay_only: bool) {
        if peer == self.me || peer == 0 {
            return;
        }
        // Cerrar cualquier intento anterior con ese peer.
        self.cerrar_peer(peer, 0, false);

        let vport = if relay_only {
            VPORT_RELAY
        } else {
            VPORT_DIRECTO
        };
        let ice = if relay_only { 0 } else { 3 };
        let opciones: Vec<sys::SteamNetworkingConfigValue_t> =
            vec![NetworkingConfigEntry::new_int32(
                NetworkingConfigValue::P2PTransportICEEnable,
                ice,
            )
            .into()];
        let mut identidad: sys::SteamNetworkingIdentity = unsafe { std::mem::zeroed() };
        unsafe {
            sys::SteamAPI_SteamNetworkingIdentity_SetSteamID64(&mut identidad, peer);
        }
        let handle = unsafe {
            sys::SteamAPI_ISteamNetworkingSockets_ConnectP2P(
                self.sockets,
                &identidad,
                vport,
                opciones.len() as i32,
                opciones.as_ptr(),
            )
        };
        if handle == sys::k_HSteamNetConnection_Invalid {
            self.log(format!(
                "[Steam] Steam rechazó la conexión con {peer} en el puerto virtual {vport}."
            ));
            let _ = self
                .evt_tx
                .send(SteamEvent::PeerDisconnected { peer, reason: 0 });
            return;
        }
        self.log(format!(
            "[Steam] Conectando con {peer} por el puerto virtual {vport} ({}).",
            if relay_only {
                "sólo relay SDR"
            } else {
                "prefiere ruta directa"
            }
        ));
        let conexion = Conexion {
            peer,
            vport,
            estado: CONNECTANDO,
            notificada: false,
            relay: relay_only,
            pop: None,
            ping_ms: None,
            ping_enviado: None,
            ultimo_link: None,
        };
        self.conexiones.insert(handle, conexion);
        self.activas.insert(peer, handle);
    }

    fn cerrar_handle(&self, handle: sys::HSteamNetConnection, motivo: i32, flush: bool) {
        if self.sockets.is_null() || handle == sys::k_HSteamNetConnection_Invalid {
            return;
        }
        unsafe {
            sys::SteamAPI_ISteamNetworkingSockets_CloseConnection(
                self.sockets,
                handle,
                motivo,
                std::ptr::null(),
                flush,
            );
        }
    }

    /// Cierra todas las conexiones de un peer. Si `flush`, primero empuja los
    /// mensajes fiables que quedaban en nuestra cola.
    fn cerrar_peer(&mut self, peer: u64, motivo: i32, flush: bool) {
        self.activas.remove(&peer);
        let handles: Vec<sys::HSteamNetConnection> = self
            .conexiones
            .iter()
            .filter(|(_, c)| c.peer == peer)
            .map(|(h, _)| *h)
            .collect();
        for handle in handles {
            if flush {
                self.reenviar_handle(handle, true);
            }
            self.cola.remove(&handle);
            self.cerrar_handle(handle, motivo, flush);
            self.conexiones.remove(&handle);
        }
    }

    fn cerrar_todo(&mut self, motivo: i32, flush: bool) {
        let handles: Vec<sys::HSteamNetConnection> = self.conexiones.keys().copied().collect();
        for handle in handles {
            if flush {
                self.reenviar_handle(handle, true);
            }
            self.cerrar_handle(handle, motivo, flush);
        }
        self.conexiones.clear();
        self.activas.clear();
        self.cola.clear();
    }

    // --- Envío ---------------------------------------------------------------

    fn enviar_ahora(&self, handle: sys::HSteamNetConnection, datos: &[u8], fiable: bool) -> i32 {
        let banderas = if fiable {
            sys::k_nSteamNetworkingSend_ReliableNoNagle
        } else {
            sys::k_nSteamNetworkingSend_UnreliableNoNagle
        };
        unsafe {
            sys::SteamAPI_ISteamNetworkingSockets_SendMessageToConnection(
                self.sockets,
                handle,
                datos.as_ptr().cast(),
                datos.len() as u32,
                banderas,
                std::ptr::null_mut(),
            ) as i32
        }
    }

    fn encolar_fiable(&mut self, handle: sys::HSteamNetConnection, datos: Vec<u8>) {
        let en_espera: usize = self
            .cola
            .get(&handle)
            .map(|c| c.iter().map(Vec::len).sum())
            .unwrap_or(0);
        if en_espera + datos.len() > MAX_RELIABLE_QUEUE {
            self.log("[Steam] Cola de control desbordada; se descarta un mensaje.");
            return;
        }
        self.cola.entry(handle).or_default().push_back(datos);
    }

    fn enviar_fiable(&mut self, handle: sys::HSteamNetConnection, datos: Vec<u8>) {
        if self.cola.contains_key(&handle) {
            self.encolar_fiable(handle, datos);
            return;
        }
        let bytes = datos.len();
        match self.enviar_ahora(handle, &datos, true) {
            c if c == sys::EResult::k_EResultOK as i32 => {}
            c if c == sys::EResult::k_EResultLimitExceeded as i32 => {
                self.encolar_fiable(handle, datos);
            }
            c if c == sys::EResult::k_EResultNoConnection as i32 => {}
            c => self.avisar_error_envio(bytes, c),
        }
    }

    fn enviar_no_fiable(&mut self, handle: sys::HSteamNetConnection, datos: &[u8]) {
        let codigo = self.enviar_ahora(handle, datos, false);
        if codigo != sys::EResult::k_EResultOK as i32
            && codigo != sys::EResult::k_EResultLimitExceeded as i32
            && codigo != sys::EResult::k_EResultNoConnection as i32
            && codigo != sys::EResult::k_EResultIgnored as i32
        {
            self.avisar_error_envio(datos.len(), codigo);
        }
    }

    fn reenviar_handle(&mut self, handle: sys::HSteamNetConnection, todo: bool) {
        let _ = todo;
        while let Some(frente) = self.cola.get(&handle).and_then(|c| c.front()).cloned() {
            let codigo = self.enviar_ahora(handle, &frente, true);
            if codigo == sys::EResult::k_EResultOK as i32 {
                if let Some(cola) = self.cola.get_mut(&handle) {
                    cola.pop_front();
                }
            } else if codigo == sys::EResult::k_EResultLimitExceeded as i32 {
                break;
            } else if codigo == sys::EResult::k_EResultNoConnection as i32 {
                self.cola.remove(&handle);
                break;
            } else {
                // Error raro: no reintentar en bucle.
                if let Some(cola) = self.cola.get_mut(&handle) {
                    cola.pop_front();
                }
                self.avisar_error_envio(frente.len(), codigo);
            }
        }
        if self.cola.get(&handle).is_some_and(VecDeque::is_empty) {
            self.cola.remove(&handle);
        }
    }

    fn reenviar_pendientes(&mut self) {
        let handles: Vec<sys::HSteamNetConnection> = self.cola.keys().copied().collect();
        for handle in handles {
            self.reenviar_handle(handle, false);
        }
    }

    // --- Recepción -------------------------------------------------------------

    fn recibir_todo(&mut self) {
        let destinos: Vec<(u64, sys::HSteamNetConnection)> =
            self.activas.iter().map(|(p, h)| (*p, *h)).collect();
        for (peer, handle) in destinos {
            self.recibir_de(peer, handle);
        }
    }

    fn recibir_de(&mut self, _peer: u64, handle: sys::HSteamNetConnection) {
        let mut mensajes: [*mut sys::SteamNetworkingMessage_t; 8] = [std::ptr::null_mut(); 8];
        loop {
            let cuantos = unsafe {
                sys::SteamAPI_ISteamNetworkingSockets_ReceiveMessagesOnConnection(
                    self.sockets,
                    handle,
                    mensajes.as_mut_ptr(),
                    mensajes.len() as i32,
                )
            };
            if cuantos <= 0 {
                return;
            }
            for ranura in mensajes.iter().take(cuantos as usize) {
                let puntero = *ranura;
                if puntero.is_null() {
                    continue;
                }
                // SAFETY: Steam entrega un mensaje válido por cada ranura; se
                // copia antes de liberarlo.
                let datos = unsafe {
                    let mensaje = &*puntero;
                    std::slice::from_raw_parts(
                        mensaje.m_pData.cast::<u8>(),
                        mensaje.m_cbSize.max(0) as usize,
                    )
                    .to_vec()
                };
                unsafe { sys::SteamAPI_SteamNetworkingMessage_t_Release(puntero) };
                self.procesar(handle, &datos);
            }
            if (cuantos as usize) < mensajes.len() {
                return;
            }
        }
    }

    fn procesar(&mut self, handle: sys::HSteamNetConnection, datos: &[u8]) {
        // Sonda interna de latencia.
        if datos.len() >= 2 && datos[0] == 0 {
            match datos[1] {
                PROBE_PING if datos.len() >= 10 => {
                    let mut eco = Vec::with_capacity(10);
                    eco.extend_from_slice(&[0, PROBE_PONG]);
                    eco.extend_from_slice(&datos[2..10]);
                    self.enviar_no_fiable(handle, &eco);
                }
                PROBE_PONG if datos.len() >= 10 => {
                    let token = u64::from_le_bytes(datos[2..10].try_into().expect("8 bytes"));
                    let ahora = Instant::now();
                    let mut cambio = false;
                    if let Some(c) = self.conexiones.get_mut(&handle) {
                        if let Some((suyo, cuando)) = c.ping_enviado {
                            if suyo == token {
                                c.ping_enviado = None;
                                c.ping_ms = Some(
                                    ahora
                                        .duration_since(cuando)
                                        .as_millis()
                                        .min(u32::MAX as u128)
                                        as u32,
                                );
                                cambio = true;
                            }
                        }
                    }
                    if cambio {
                        self.emitir_link(handle, false);
                    }
                }
                _ => {}
            }
            return;
        }

        if let Some(c) = self.conexiones.get(&handle) {
            let peer = c.peer;
            let _ = self.evt_tx.send(SteamEvent::Message {
                peer,
                data: datos.to_vec(),
            });
        }
    }

    // --- Callbacks de estado ---------------------------------------------------

    fn procesar_cambios(&mut self, cambios: Vec<ConnectionChanged>) {
        for cambio in cambios {
            let info = cambio.info();
            let handle = cambio.0.m_hConn;
            let estado = info.m_eState as i32;
            let peer = cambio.peer();

            // Conexión entrante nueva: aceptarla.
            if estado == CONNECTANDO && !self.conexiones.contains_key(&handle) {
                if let Some(&vport) = self.escuchas.get(&info.m_hListenSocket) {
                    let Some(peer) = peer else {
                        self.cerrar_handle(handle, 0, false);
                        continue;
                    };
                    if peer == self.me || self.bloqueados.contains(&peer) {
                        self.cerrar_handle(handle, REASON_BLOCKED, false);
                        self.log(format!(
                            "[Steam] Conexión entrante rechazada (peer {peer})."
                        ));
                        continue;
                    }
                    let resultado = unsafe {
                        sys::SteamAPI_ISteamNetworkingSockets_AcceptConnection(self.sockets, handle)
                    };
                    if resultado as i32 != sys::EResult::k_EResultOK as i32 {
                        self.log(format!(
                            "[Steam] No se pudo aceptar la conexión de {peer} (código {}).",
                            resultado as i32
                        ));
                        self.cerrar_handle(handle, 0, false);
                        continue;
                    }
                    // Si ya había una conexión activa con ese peer (reconexión
                    // o cambio de puerto virtual), la nueva manda.
                    if let Some(vieja) = self.activas.insert(peer, handle) {
                        if vieja != handle {
                            self.conexiones.remove(&vieja);
                            self.cola.remove(&vieja);
                            self.cerrar_handle(vieja, 0, false);
                        }
                    }
                    self.conexiones.insert(
                        handle,
                        Conexion {
                            peer,
                            vport,
                            estado: CONNECTANDO,
                            notificada: false,
                            relay: vport == VPORT_RELAY,
                            pop: None,
                            ping_ms: None,
                            ping_enviado: None,
                            ultimo_link: None,
                        },
                    );
                    self.log(format!(
                        "[Steam] Conexión entrante de {peer} por el puerto virtual {vport}."
                    ));
                    continue;
                }
            }

            let Some(c) = self.conexiones.get_mut(&handle) else {
                // Handle de una conexión ya sustituida o cerrada por nosotros.
                if estado == CERRADO_POR_PEER || estado == PROBLEMA_LOCAL || estado == CONECTADO {
                    // Nada que hacer.
                }
                continue;
            };
            c.estado = estado;
            let peer = c.peer;
            match estado {
                CONECTADO => {
                    let primera = !c.notificada;
                    c.notificada = true;
                    if primera {
                        self.refrescar_una(handle);
                        let (relay, vport) = self
                            .conexiones
                            .get(&handle)
                            .map(|c| (c.relay, c.vport))
                            .unwrap_or((false, VPORT_DIRECTO));
                        self.log(format!(
                            "[Steam] Conectado con {peer} ({}, vport {vport}).",
                            if relay { "relay SDR" } else { "ruta directa" }
                        ));
                        let _ = self
                            .evt_tx
                            .send(SteamEvent::PeerConnected { peer, relay, vport });
                    }
                }
                CERRADO_POR_PEER | PROBLEMA_LOCAL => {
                    let conn = self.conexiones.remove(&handle).expect("recién comprobada");
                    let era_activa = self.activas.get(&conn.peer) == Some(&handle);
                    if era_activa {
                        self.activas.remove(&conn.peer);
                    }
                    self.cola.remove(&handle);
                    self.cerrar_handle(handle, 0, false);
                    self.log(format!(
                        "[Steam] Conexión con {} cerrada (motivo {}).",
                        conn.peer, info.m_eEndReason
                    ));
                    if era_activa {
                        let _ = self.evt_tx.send(SteamEvent::PeerDisconnected {
                            peer: conn.peer,
                            reason: info.m_eEndReason,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    // --- Telemetría y sondeos --------------------------------------------------

    fn refrescar_una(&mut self, handle: sys::HSteamNetConnection) {
        let mut info: sys::SteamNetConnectionInfo_t = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            sys::SteamAPI_ISteamNetworkingSockets_GetConnectionInfo(self.sockets, handle, &mut info)
        };
        if !ok {
            return;
        }
        if let Some(c) = self.conexiones.get_mut(&handle) {
            c.relay = info.m_nFlags & sys::k_nSteamNetworkConnectionInfoFlags_Relayed != 0;
            c.pop = pop_legible(info.m_idPOPRelay);
        }
    }

    fn emitir_link(&mut self, handle: sys::HSteamNetConnection, forzar: bool) {
        let Some(c) = self.conexiones.get_mut(&handle) else {
            return;
        };
        let actual = (c.relay, c.vport, c.ping_ms);
        if !forzar && c.ultimo_link == Some(actual) {
            return;
        }
        c.ultimo_link = Some(actual);
        let peer = c.peer;
        let _ = self.evt_tx.send(SteamEvent::Link {
            peer,
            relay: actual.0,
            vport: actual.1,
            ping_ms: actual.2,
        });
    }

    fn refrescar_todo(&mut self) {
        let handles: Vec<sys::HSteamNetConnection> = self.activas.values().copied().collect();
        for handle in handles {
            self.refrescar_una(handle);
            self.emitir_link(handle, false);
        }
    }

    fn enviar_pings(&mut self) {
        let ahora = Instant::now();
        let handles: Vec<sys::HSteamNetConnection> = self.activas.values().copied().collect();
        for handle in handles {
            let Some(c) = self.conexiones.get_mut(&handle) else {
                continue;
            };
            if c.estado != CONECTADO {
                continue;
            }
            let token = self.arranque.elapsed().as_millis() as u64;
            c.ping_enviado = Some((token, ahora));
            let mut sonda = Vec::with_capacity(10);
            sonda.extend_from_slice(&[0, PROBE_PING]);
            sonda.extend_from_slice(&token.to_le_bytes());
            self.enviar_no_fiable(handle, &sonda);
        }
    }

    // --- Bucle -----------------------------------------------------------------

    fn atender(
        &mut self,
        cmd_rx: &Receiver<SteamCmd>,
        cambios: &Arc<Mutex<Vec<ConnectionChanged>>>,
    ) -> bool {
        let ahora = Instant::now();

        let lista = match cambios.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(_) => Vec::new(),
        };
        self.procesar_cambios(lista);
        self.recibir_todo();
        self.reenviar_pendientes();

        loop {
            match cmd_rx.try_recv() {
                Ok(SteamCmd::Shutdown) => {
                    self.cerrar_todo(REASON_LEFT, false);
                    return false;
                }
                Ok(cmd) => self.ejecutar(cmd),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.cerrar_todo(REASON_LEFT, false);
                    return false;
                }
            }
        }

        self.recibir_todo();

        if ahora.duration_since(self.ultimo_ping) >= PING_INTERVAL {
            self.ultimo_ping = ahora;
            self.enviar_pings();
        }
        if ahora.duration_since(self.ultima_info) >= INFO_INTERVAL {
            self.ultima_info = ahora;
            self.refrescar_todo();
        }
        if ahora.duration_since(self.ultimo_relay) >= RELAY_INTERVAL {
            self.ultimo_relay = ahora;
            self.refrescar_relay(false);
        }
        true
    }

    fn ejecutar(&mut self, cmd: SteamCmd) {
        match cmd {
            SteamCmd::Connect { peer, relay_only } => self.conectar(peer, relay_only),
            SteamCmd::DisconnectPeer {
                peer,
                reason,
                flush,
            } => self.cerrar_peer(peer, reason, flush),
            SteamCmd::CloseAll { reason, flush } => self.cerrar_todo(reason, flush),
            SteamCmd::Send {
                peer,
                data,
                reliable,
            } => {
                let Some(&handle) = self.activas.get(&peer) else {
                    return;
                };
                if reliable {
                    self.enviar_fiable(handle, data);
                } else {
                    self.enviar_no_fiable(handle, &data);
                }
            }
            SteamCmd::SetBlocked { peer, blocked } => {
                if blocked {
                    self.bloqueados.insert(peer);
                } else {
                    self.bloqueados.remove(&peer);
                }
            }
            SteamCmd::Shutdown => {}
        }
    }
}

fn pop_legible(pop: u32) -> Option<String> {
    if pop == 0 {
        return None;
    }
    let limpio: String = pop
        .to_le_bytes()
        .iter()
        .take_while(|b| **b != 0)
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|b| *b as char)
        .collect();
    (!limpio.is_empty()).then_some(limpio)
}

fn texto_disponibilidad(valor: i32) -> &'static str {
    match valor {
        100 => "lista",
        3 => "conectando a la red de relays",
        2 => "esperando turno",
        1 => "no iniciada",
        -10 => "reintentando",
        -100 => "disponible anteriormente",
        -101 => "no disponible",
        -102 => "no se puede intentar",
        _ => "desconocida",
    }
}

// ============================================================================
// Arranque
// ============================================================================

/// Lanza el hilo que posee Steamworks y devuelve los canales de mando/eventos.
///
/// No bloquea: el logon anónimo (que puede tardar unos segundos) llega como
/// [`SteamEvent::LoggedOn`] o [`SteamEvent::Fatal`].
pub fn spawn() -> (Sender<SteamCmd>, Receiver<SteamEvent>) {
    let (cmd_tx, cmd_rx) = channel::<SteamCmd>();
    let (evt_tx, evt_rx) = channel::<SteamEvent>();

    let _ = std::thread::Builder::new()
        .name("vozlink-steam".to_string())
        .spawn(move || steam_thread(cmd_rx, evt_tx));
    (cmd_tx, evt_rx)
}

fn fatal(evt_tx: &Sender<SteamEvent>, texto: impl Into<String>) {
    let _ = evt_tx.send(SteamEvent::Fatal(texto.into()));
}

fn steam_thread(cmd_rx: Receiver<SteamCmd>, evt_tx: Sender<SteamEvent>) {
    // `steam_appid.txt` debe existir antes de inicializar si Steam no arrancó
    // el proceso. `prepare_environment` ya lo escribe; se insiste por si el
    // hilo se usa desde una sonda o un test.
    crate::steam_bootstrap::write_steam_appid_file();

    let query_port = match free_udp_port() {
        Ok(p) => p,
        Err(e) => {
            fatal(
                &evt_tx,
                format!("No se pudo reservar un puerto UDP local: {e}"),
            );
            return;
        }
    };

    let (server, client) = match Server::init(
        Ipv4Addr::UNSPECIFIED,
        27015,
        query_port,
        ServerMode::NoAuthentication,
        "vozlink-1",
    ) {
        Ok(v) => v,
        Err(e) => {
            fatal(
                &evt_tx,
                format!("No se pudo iniciar el GameServer anónimo (AppID {APP_ID}): {e}"),
            );
            return;
        }
    };

    // Mantener vivo el segundo handle de la API mientras viva el hilo.
    let _client = client;

    server.set_product(APP_ID);
    server.set_game_description("VozLink");
    server.set_dedicated_server(true);

    // Cambios de estado de conexión SDR: se encolan y se procesan fuera del
    // callback para no reentrar en la API durante el despacho.
    let cambios: Arc<Mutex<Vec<ConnectionChanged>>> = Arc::new(Mutex::new(Vec::new()));
    let cambios_cb = Arc::clone(&cambios);
    let _cb_conexiones = server.register_callback(move |cambio: ConnectionChanged| {
        if let Ok(mut lista) = cambios_cb.lock() {
            lista.push(cambio);
        }
    });

    let evt_fallo = evt_tx.clone();
    let _cb_fallo = server.register_callback(move |f: steamworks::SteamServerConnectFailure| {
        let _ = evt_fallo.send(SteamEvent::Log(format!(
            "[Steam] Logon anónimo: {:?} (reintentando={}).",
            f.reason, f.still_retrying
        )));
    });

    server.log_on_anonymous();

    let mut transporte: Option<Transport> = None;
    let mut ultimo_relog = Instant::now();
    let mut arranque = Instant::now();
    let mut avisado = false;

    loop {
        server.run_callbacks();

        if transporte.is_none() {
            let id = server.steam_id();
            let asignada = !id.is_invalid()
                && id.account_type() == steamworks::AccountType::AnonGameServer
                && id.account_id().raw() != 0;
            if asignada {
                let raw = id.raw();
                let sockets =
                    unsafe { sys::SteamAPI_SteamGameServerNetworkingSockets_SteamAPI_v012() };
                let utils = unsafe { sys::SteamAPI_SteamNetworkingUtils_SteamAPI_v004() };
                let mut nuevo = Transport::nuevo(evt_tx.clone(), raw, sockets, utils);
                nuevo.preparar_red();
                transporte = Some(nuevo);
                let _ = evt_tx.send(SteamEvent::LoggedOn { id: raw });
            } else {
                if ultimo_relog.elapsed() >= Duration::from_secs(10) {
                    ultimo_relog = Instant::now();
                    server.log_on_anonymous();
                }
                if !avisado && arranque.elapsed() >= LOGON_TIMEOUT {
                    avisado = true;
                    let _ = evt_tx.send(SteamEvent::LogonFailed(format!(
                        "Steam no asignó el GameServer anónimo en {} s. \
                         Comprueba la conexión a Internet y que UDP no esté bloqueado.",
                        LOGON_TIMEOUT.as_secs()
                    )));
                }
            }
        }

        if let Some(t) = transporte.as_mut() {
            if !t.atender(&cmd_rx, &cambios) {
                return;
            }
        } else {
            // Sin transporte aún: si llega Shutdown o se cierra el canal, salir.
            match cmd_rx.try_recv() {
                Ok(SteamCmd::Shutdown) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                _ => {}
            }
        }

        // Si el logon tardó y luego tuvo éxito, reiniciar el aviso para el
        // siguiente arranque no aplica (el transporte ya no se suelta).
        if transporte.is_some() {
            arranque = Instant::now();
        }

        std::thread::sleep(PUMP_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pop_legible_extrae_el_codigo() {
        let pop = u32::from_le_bytes(*b"iad\0");
        assert_eq!(pop_legible(pop).as_deref(), Some("iad"));
        assert_eq!(pop_legible(0), None);
    }

    #[test]
    fn el_puerto_udp_libre_es_no_cero() {
        assert_ne!(free_udp_port().unwrap(), 0);
    }
}
