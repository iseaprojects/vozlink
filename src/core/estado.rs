//! Máquina de estados de la sala, independiente de hilos y canales.
//!
//! `EstadoSala` recibe eventos ya normalizados (`CoreCmd`, `SteamEvent`,
//! `AudioEvent` y el reloj) y decide qué hacer. Lo que quiere enviar al
//! transporte o al audio no lo ejecuta directamente: lo deja en dos colas de
//! efectos (`steam_cmd` y `audio_cmd`) que el envoltorio `Nucleo` drena.
//! Así puede probarse de forma determinista, sin Steam ni dispositivos reales.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use crate::audio::{AudioCmd, AudioEvent, AudioShared};
use crate::code::{decode_room_code, encode_room_code, is_anon_game_server};
use crate::core::modelo::{
    AppView, Aviso, CoreCmd, EnlaceVista, Fase, LineaRegistro, Nivel, ParticipanteVista, Rol,
    SteamUi,
};
use crate::core::texto::{
    describir_ruta, limpiar_nombre, limpiar_pin, limpiar_sala, motivo_recortado,
};
use crate::core::{
    HANDSHAKE_TIMEOUT, JOIN_TIMEOUT, MAX_LOG, MAX_PENDIENTES, NOTICE_TTL, PENDING_TIMEOUT,
    PING_INTERVAL,
};
use crate::protocol::{self, DecodeError, Message, RejectCode, RosterEntry, MAX_PARTICIPANTS};
use crate::steam::{self, SteamCmd, SteamEvent};

struct Pendiente {
    relay: bool,
    vport: i32,
    conectado: Instant,
}

struct Participante {
    id: u32,
    steam_id: u64,
    nombre: String,
    es_anfitrion: bool,
    silenciado: bool,
    ensordecido: bool,
    #[allow(dead_code)]
    unido: Instant,
    relay: Option<bool>,
    vport: Option<i32>,
    ping_transporte: Option<u32>,
    ping_app: Option<u32>,
    ultimo_ping_enviado: Option<(u64, Instant)>,
    tramas_voz_rx: u64,
    #[allow(dead_code)]
    tramas_voz_tx: u64,
    #[allow(dead_code)]
    ultimo_audio: Option<Instant>,
}

pub(crate) struct EstadoSala {
    steam_ui: SteamUi,
    steam_listo: bool,
    mi_steam_id: Option<u64>,

    fase: Fase,
    fase_desde: Instant,
    rol: Option<Rol>,
    mi_id: u32,
    host_id: u32,
    nombre_sala: String,
    /// PIN exigido por el anfitrión (vacío = sin PIN).
    pin_sala: String,
    /// La sala activa tiene PIN. El invitado lo deduce del PIN que tuvo que
    /// escribir para entrar (no se reenvía el PIN en ningún mensaje).
    sala_con_pin: bool,
    host_steam_id: Option<u64>,
    pendientes: HashMap<u64, Pendiente>,
    participantes: HashMap<u32, Participante>,
    siguiente_id: u32,
    /// Bloqueos del anfitrión: duran lo que dure el proceso.
    bloqueados: HashSet<u64>,

    // Invitado
    codigo_objetivo: Option<String>,
    unirse_desde: Option<Instant>,
    saludo_enviado: Option<Instant>,
    pin_intento: String,
    mi_nombre: String,
    enlace_host: EnlaceVista,
    ping_host_pendiente: Option<(u64, Instant)>,
    roster_inicial: bool,

    // Estado local
    muteado: bool,
    ensordecido: bool,
    muteado_previo: bool,
    nonce: u64,
    ultimo_ping: Instant,
    aviso_hasta: Option<Instant>,
    apagar: bool,

    // Efectos pendientes de ejecutar por el envoltorio.
    steam_cmd: Vec<SteamCmd>,
    audio_cmd: Vec<AudioCmd>,

    // Datos que el envoltorio copia a `AppView`.
    registro: Vec<LineaRegistro>,
    aviso: Option<Aviso>,
}

impl EstadoSala {
    /// Estado recién arrancado: Steam todavía se está iniciando y estamos en el
    /// lobby.
    pub(crate) fn nueva() -> Self {
        Self {
            steam_ui: SteamUi::Starting,
            steam_listo: false,
            mi_steam_id: None,
            fase: Fase::Lobby,
            fase_desde: Instant::now(),
            rol: None,
            mi_id: 0,
            host_id: 0,
            nombre_sala: String::new(),
            pin_sala: String::new(),
            sala_con_pin: false,
            host_steam_id: None,
            pendientes: HashMap::new(),
            participantes: HashMap::new(),
            siguiente_id: 2,
            bloqueados: HashSet::new(),
            codigo_objetivo: None,
            unirse_desde: None,
            saludo_enviado: None,
            pin_intento: String::new(),
            mi_nombre: String::new(),
            enlace_host: EnlaceVista::default(),
            ping_host_pendiente: None,
            roster_inicial: false,
            muteado: false,
            ensordecido: false,
            muteado_previo: false,
            nonce: 0,
            ultimo_ping: Instant::now(),
            aviso_hasta: None,
            apagar: false,
            steam_cmd: Vec::new(),
            audio_cmd: Vec::new(),
            registro: Vec::new(),
            aviso: None,
        }
    }

    // --- Utilidades de publicación -------------------------------------------

    /// Añade una línea al registro (que el envoltorio copiará a la vista).
    pub(crate) fn registrar(&mut self, nivel: Nivel, texto: impl Into<String>) {
        self.registro.push(LineaRegistro {
            nivel,
            texto: texto.into(),
        });
        if self.registro.len() > MAX_LOG {
            let sobran = self.registro.len() - MAX_LOG;
            self.registro.drain(..sobran);
        }
    }

    /// Registra una línea y la muestra como aviso destacado.
    fn avisar(&mut self, nivel: Nivel, texto: impl Into<String>) {
        let texto = texto.into();
        self.registrar(nivel, texto.clone());
        self.aviso = Some(Aviso { nivel, texto });
        self.aviso_hasta = Some(Instant::now() + NOTICE_TTL);
    }

    fn poner_fase(&mut self, fase: Fase) {
        if self.fase != fase {
            self.fase = fase;
            self.fase_desde = Instant::now();
        }
    }

    fn enviar_steam(&mut self, cmd: SteamCmd) {
        self.steam_cmd.push(cmd);
    }

    fn enviar_audio(&mut self, cmd: AudioCmd) {
        self.audio_cmd.push(cmd);
    }

    fn enviar_mensaje(&mut self, peer: u64, msg: &Message, reliable: bool) {
        if matches!(msg, Message::Audio { .. }) {
            return;
        }
        let data = protocol::encode(msg);
        self.enviar_steam(SteamCmd::Send {
            peer,
            data,
            reliable,
        });
    }

    fn enviar_rechazo(&mut self, peer: u64, code: RejectCode, motivo: &str) {
        self.enviar_mensaje(
            peer,
            &Message::Reject {
                code,
                reason: motivo_recortado(motivo),
            },
            true,
        );
    }

    // --- Interfaz con el envoltorio ------------------------------------------

    /// Efectos para el hilo de Steam acumulados desde la última llamada.
    pub(crate) fn tomar_steam(&mut self) -> Vec<SteamCmd> {
        std::mem::take(&mut self.steam_cmd)
    }

    /// Efectos para el hilo de audio acumulados desde la última llamada.
    pub(crate) fn tomar_audio(&mut self) -> Vec<AudioCmd> {
        std::mem::take(&mut self.audio_cmd)
    }

    pub(crate) fn apagar(&self) -> bool {
        self.apagar
    }

    /// El entorno no tiene las DLL del cliente de Steam: se informa en la vista.
    pub(crate) fn marcar_entorno_no_listo(&mut self, texto: &str) {
        self.steam_listo = false;
        self.steam_ui = SteamUi::Failed(texto.to_string());
        self.avisar(Nivel::Error, texto);
    }

    /// Instantánea para la interfaz. `audio` y `hablantes` vienen del hilo de
    /// audio; aquí sólo se leen.
    pub(crate) fn vista(
        &self,
        audio: &AudioShared,
        hablantes: &HashSet<u32>,
        descartes: u64,
    ) -> AppView {
        let rol = self.rol;
        let mi_id = (self.mi_id != 0).then_some(self.mi_id);

        let mut participantes: Vec<ParticipanteVista> = self
            .participantes
            .values()
            .map(|p| {
                let es_yo = Some(p.id) == mi_id;
                let hablando = if es_yo {
                    audio.in_room && audio.gate_open && !audio.muted && !audio.deafened
                } else {
                    hablantes.contains(&p.id)
                };
                let (relay, vport, ping_app, ping_trans) = if rol == Some(Rol::Invitado) {
                    if p.es_anfitrion {
                        (
                            self.enlace_host.relay,
                            self.enlace_host.vport,
                            self.enlace_host.ping_ms,
                            self.enlace_host.ping_transporte_ms,
                        )
                    } else {
                        (None, None, None, None)
                    }
                } else {
                    (p.relay, p.vport, p.ping_app, p.ping_transporte)
                };
                ParticipanteVista {
                    id: p.id,
                    nombre: p.nombre.clone(),
                    es_anfitrion: p.es_anfitrion,
                    es_yo,
                    silenciado: p.silenciado,
                    ensordecido: p.ensordecido,
                    hablando,
                    relay,
                    vport,
                    ping_ms: ping_app.or(ping_trans),
                    ping_transporte_ms: ping_trans,
                    tramas_voz: p.tramas_voz_rx,
                    steam_id: if rol == Some(Rol::Anfitrion) || p.es_anfitrion {
                        Some(p.steam_id)
                    } else {
                        None
                    },
                }
            })
            .collect();
        participantes.sort_by_key(|p| (!p.es_anfitrion, p.id));

        let mut bloqueados: Vec<u64> = self.bloqueados.iter().copied().collect();
        bloqueados.sort_unstable();

        let codigo_sala = match (self.fase, self.rol) {
            (Fase::EnSala, Some(Rol::Anfitrion)) => self.mi_steam_id.map(encode_room_code),
            _ => self.codigo_objetivo.clone(),
        };
        let enlace_propio = if rol == Some(Rol::Invitado) && self.fase != Fase::Lobby {
            Some(self.enlace_host.clone())
        } else {
            None
        };

        let mut v = AppView::inicial();
        v.steam = self.steam_ui.clone();
        v.fase = self.fase;
        v.fase_desde = self.fase_desde;
        v.rol = self.rol;
        v.codigo_propio = match &self.steam_ui {
            SteamUi::Ready { code, .. } => Some(code.clone()),
            _ => None,
        };
        v.codigo_sala = codigo_sala;
        v.host_steam_id = self.host_steam_id;
        v.mi_steam_id = self.mi_steam_id;
        v.mi_id = mi_id;
        v.id_anfitrion = if self.host_id != 0 { self.host_id } else { 1 };
        v.nombre_sala = self.nombre_sala.clone();
        v.sala_con_pin = self.sala_con_pin;
        v.participantes = participantes;
        v.bloqueados = bloqueados;
        v.enlace_propio = enlace_propio;
        v.hablando_yo = audio.in_room && audio.gate_open && !audio.muted && !audio.deafened;
        v.descartes_buffer = descartes;
        v.aviso = self.aviso.clone();
        v.registro = self.registro.clone();
        v
    }

    // --- Roster ---------------------------------------------------------------

    fn roster_actual(&self) -> Vec<RosterEntry> {
        let mut lista: Vec<RosterEntry> = self
            .participantes
            .values()
            .map(|p| RosterEntry {
                id: p.id,
                is_host: p.es_anfitrion,
                muted: p.silenciado,
                deafened: p.ensordecido,
                name: p.nombre.clone(),
            })
            .collect();
        lista.sort_by_key(|p| (!p.is_host, p.id));
        lista
    }

    fn broadcast_roster(&mut self) {
        if self.rol != Some(Rol::Anfitrion) || self.fase != Fase::EnSala {
            return;
        }
        let data = protocol::encode(&Message::Roster {
            participants: self.roster_actual(),
        });
        let destinos: Vec<u64> = self
            .participantes
            .values()
            .filter(|p| !p.es_anfitrion)
            .map(|p| p.steam_id)
            .collect();
        for peer in destinos {
            self.enviar_steam(SteamCmd::Send {
                peer,
                data: data.clone(),
                reliable: true,
            });
        }
    }

    /// Tras altas, bajas o cambios de estado: reparte la lista y ajusta el audio.
    fn tras_cambio_roster(&mut self) {
        self.broadcast_roster();
        let ids: Vec<u32> = self.participantes.keys().copied().collect();
        self.enviar_audio(AudioCmd::SetRoster(ids));
    }

    fn sincronizar_estado_propio(&mut self) {
        if self.fase != Fase::EnSala || self.mi_id == 0 {
            return;
        }
        if let Some(yo) = self.participantes.get_mut(&self.mi_id) {
            yo.silenciado = self.muteado;
            yo.ensordecido = self.ensordecido;
        }
        match self.rol {
            Some(Rol::Anfitrion) => self.broadcast_roster(),
            Some(Rol::Invitado) => {
                if let Some(host) = self.host_steam_id {
                    self.enviar_mensaje(
                        host,
                        &Message::State {
                            muted: self.muteado,
                            deafened: self.ensordecido,
                        },
                        true,
                    );
                }
            }
            None => {}
        }
    }

    // --- Sesión ---------------------------------------------------------------

    fn limpiar_sesion(&mut self) {
        self.fase = Fase::Lobby;
        self.fase_desde = Instant::now();
        self.rol = None;
        self.mi_id = 0;
        self.host_id = 0;
        self.nombre_sala.clear();
        self.pin_sala.clear();
        self.sala_con_pin = false;
        self.host_steam_id = None;
        self.codigo_objetivo = None;
        self.unirse_desde = None;
        self.saludo_enviado = None;
        self.pin_intento.clear();
        self.pendientes.clear();
        self.participantes.clear();
        self.siguiente_id = 2;
        self.enlace_host = EnlaceVista::default();
        self.ping_host_pendiente = None;
        self.roster_inicial = false;
        self.enviar_audio(AudioCmd::SetInRoom(false));
        self.enviar_audio(AudioCmd::ResetPlayback);
        self.enviar_audio(AudioCmd::SetRoster(Vec::new()));
    }

    fn anfitrion_cerrar_sala(&mut self) {
        let invitados: Vec<u64> = self
            .participantes
            .values()
            .filter(|p| !p.es_anfitrion)
            .map(|p| p.steam_id)
            .collect();
        for peer in invitados {
            self.enviar_mensaje(peer, &Message::RoomClosed, true);
        }
        self.enviar_steam(SteamCmd::CloseAll {
            reason: steam::REASON_ROOM_CLOSED,
            flush: true,
        });
        self.limpiar_sesion();
        self.avisar(Nivel::Info, "Cerraste la sala.");
    }

    fn invitado_salir(&mut self, aviso: Option<&str>) {
        if self.fase == Fase::EnSala {
            if let Some(host) = self.host_steam_id {
                self.enviar_mensaje(host, &Message::Bye, true);
            }
        }
        self.enviar_steam(SteamCmd::CloseAll {
            reason: steam::REASON_LEFT,
            flush: true,
        });
        self.limpiar_sesion();
        if let Some(texto) = aviso {
            self.avisar(Nivel::Info, texto);
        }
    }

    fn fallo_union(&mut self, texto: &str) {
        self.enviar_steam(SteamCmd::CloseAll {
            reason: steam::REASON_LEFT,
            flush: false,
        });
        self.limpiar_sesion();
        self.avisar(Nivel::Error, texto);
    }

    // --- Eventos de Steam -----------------------------------------------------

    pub(crate) fn procesar_steam(&mut self, ev: SteamEvent) {
        match ev {
            SteamEvent::Log(texto) => self.registrar(Nivel::Info, texto),
            SteamEvent::LogonFailed(texto) => {
                self.registrar(Nivel::Error, format!("[Steam] {texto}"));
                self.avisar(
                    Nivel::Aviso,
                    "Steam está tardando en asignar la sala. Se reintenta solo.",
                );
            }
            SteamEvent::Fatal(texto) => {
                self.registrar(Nivel::Error, format!("[Steam] {texto}"));
                self.steam_listo = false;
                self.steam_ui = SteamUi::Failed(texto);
                self.avisar(
                    Nivel::Error,
                    "No se pudo iniciar Steam. Revisa el registro.",
                );
            }
            SteamEvent::LoggedOn { id } => {
                let code = encode_room_code(id);
                self.steam_listo = true;
                self.mi_steam_id = Some(id);
                self.steam_ui = SteamUi::Ready {
                    id,
                    code: code.clone(),
                };
                self.avisar(
                    Nivel::Ok,
                    format!("Steam listo. Código del proceso: {code}"),
                );
            }
            SteamEvent::PeerConnected { peer, relay, vport } => {
                self.al_peer_conectado(peer, relay, vport)
            }
            SteamEvent::PeerDisconnected { peer, reason } => {
                self.al_peer_desconectado(peer, reason)
            }
            SteamEvent::Message { peer, data } => self.al_mensaje(peer, &data),
            SteamEvent::Link {
                peer,
                relay,
                vport,
                ping_ms,
            } => self.al_enlace(peer, relay, vport, ping_ms),
        }
    }

    fn al_peer_conectado(&mut self, peer: u64, relay: bool, vport: i32) {
        match (self.fase, self.rol) {
            (Fase::EnSala, Some(Rol::Anfitrion)) => {
                if self.bloqueados.contains(&peer) {
                    self.enviar_steam(SteamCmd::DisconnectPeer {
                        peer,
                        reason: steam::REASON_BLOCKED,
                        flush: false,
                    });
                    return;
                }
                let ya_pendiente = self.pendientes.contains_key(&peer);
                let es_reconexion = self
                    .participantes
                    .values()
                    .any(|p| !p.es_anfitrion && p.steam_id == peer);
                if !ya_pendiente && !es_reconexion && self.pendientes.len() >= MAX_PENDIENTES {
                    self.enviar_steam(SteamCmd::DisconnectPeer {
                        peer,
                        reason: 0,
                        flush: false,
                    });
                    self.registrar(
                        Nivel::Aviso,
                        "[Sala] Demasiadas conexiones pendientes; se rechazó una.",
                    );
                    return;
                }
                // ¿Reconexión de alguien que ya estaba? La conexión nueva manda.
                let existente = self
                    .participantes
                    .values()
                    .find(|p| !p.es_anfitrion && p.steam_id == peer)
                    .map(|p| (p.id, p.nombre.clone()));
                if let Some((id, nombre)) = existente {
                    self.participantes.remove(&id);
                    self.enviar_audio(AudioCmd::Ingest {
                        sender: id,
                        seq: 0,
                        voice: false,
                        data: Vec::new(),
                    });
                    self.tras_cambio_roster();
                    self.registrar(Nivel::Aviso, format!("[Sala] {nombre} se reconectó."));
                }
                self.pendientes.insert(
                    peer,
                    Pendiente {
                        relay,
                        vport,
                        conectado: Instant::now(),
                    },
                );
                self.registrar(
                    Nivel::Info,
                    format!(
                        "[Red] Conexión entrante de {peer} ({}).",
                        describir_ruta(relay)
                    ),
                );
            }
            (Fase::Uniendo, Some(Rol::Invitado)) => {
                if Some(peer) != self.host_steam_id || self.saludo_enviado.is_some() {
                    return;
                }
                self.enlace_host.relay = Some(relay);
                self.enlace_host.vport = Some(vport);
                let hello = Message::Hello {
                    name: limpiar_nombre(&self.mi_nombre, "Invitado"),
                    pin: limpiar_pin(&self.pin_intento),
                };
                self.enviar_mensaje(peer, &hello, true);
                self.saludo_enviado = Some(Instant::now());
                self.registrar(
                    Nivel::Info,
                    format!(
                        "[Red] Conectado con el anfitrión ({}). Saludando…",
                        describir_ruta(relay)
                    ),
                );
            }
            (Fase::EnSala, Some(Rol::Invitado)) => {
                if Some(peer) != self.host_steam_id {
                    self.enviar_steam(SteamCmd::DisconnectPeer {
                        peer,
                        reason: 0,
                        flush: false,
                    });
                }
            }
            _ => {
                self.enviar_steam(SteamCmd::DisconnectPeer {
                    peer,
                    reason: 0,
                    flush: false,
                });
            }
        }
    }

    fn al_peer_desconectado(&mut self, peer: u64, reason: i32) {
        match self.rol {
            Some(Rol::Anfitrion) => {
                self.pendientes.remove(&peer);
                let id = self
                    .participantes
                    .values()
                    .find(|p| !p.es_anfitrion && p.steam_id == peer)
                    .map(|p| p.id);
                if let Some(id) = id {
                    if let Some(p) = self.participantes.remove(&id) {
                        self.enviar_audio(AudioCmd::Ingest {
                            sender: id,
                            seq: 0,
                            voice: false,
                            data: Vec::new(),
                        });
                        self.tras_cambio_roster();
                        self.registrar(
                            Nivel::Aviso,
                            format!("[Sala] {} se desconectó (motivo {reason}).", p.nombre),
                        );
                        self.avisar(Nivel::Aviso, format!("{} salió de la sala.", p.nombre));
                    }
                }
            }
            Some(Rol::Invitado)
                if Some(peer) == self.host_steam_id
                    && (self.fase == Fase::Uniendo || self.fase == Fase::EnSala) =>
            {
                let texto = if self.fase == Fase::Uniendo {
                    "No se pudo establecer la conexión con el anfitrión."
                } else {
                    "Se perdió la conexión con la sala."
                };
                self.enviar_steam(SteamCmd::CloseAll {
                    reason: steam::REASON_LEFT,
                    flush: false,
                });
                self.limpiar_sesion();
                self.avisar(Nivel::Error, texto);
            }
            Some(Rol::Invitado) => {}
            None => {}
        }
    }

    fn al_enlace(&mut self, peer: u64, relay: bool, vport: i32, ping_ms: Option<u32>) {
        match self.rol {
            Some(Rol::Anfitrion) => {
                if let Some(p) = self
                    .participantes
                    .values_mut()
                    .find(|p| !p.es_anfitrion && p.steam_id == peer)
                {
                    p.relay = Some(relay);
                    p.vport = Some(vport);
                    p.ping_transporte = ping_ms;
                } else if let Some(pend) = self.pendientes.get_mut(&peer) {
                    pend.relay = relay;
                    pend.vport = vport;
                }
            }
            Some(Rol::Invitado) if Some(peer) == self.host_steam_id => {
                self.enlace_host.relay = Some(relay);
                self.enlace_host.vport = Some(vport);
                self.enlace_host.ping_transporte_ms = ping_ms;
                if self.host_id != 0 {
                    if let Some(h) = self.participantes.get_mut(&self.host_id) {
                        h.relay = Some(relay);
                        h.vport = Some(vport);
                        h.ping_transporte = ping_ms;
                    }
                }
            }
            Some(Rol::Invitado) => {}
            None => {}
        }
    }

    fn al_mensaje(&mut self, peer: u64, data: &[u8]) {
        let msg = match protocol::decode(data) {
            Ok(m) => m,
            Err(DecodeError::NotVozLink) => return,
            Err(DecodeError::UnsupportedVersion(v)) => {
                if self.rol == Some(Rol::Anfitrion) && self.fase == Fase::EnSala {
                    let motivo = format!(
                        "Versión de protocolo incompatible (la tuya es {v}; VozLink usa {}).",
                        protocol::PROTOCOL_VERSION
                    );
                    self.enviar_rechazo(peer, RejectCode::BadVersion, &motivo);
                    self.pendientes.remove(&peer);
                    let era_invitado = self
                        .participantes
                        .values()
                        .any(|p| !p.es_anfitrion && p.steam_id == peer);
                    self.enviar_steam(SteamCmd::DisconnectPeer {
                        peer,
                        reason: steam::REASON_KICKED,
                        flush: true,
                    });
                    if era_invitado {
                        let id = self
                            .participantes
                            .values()
                            .find(|p| !p.es_anfitrion && p.steam_id == peer)
                            .map(|p| p.id);
                        if let Some(id) = id {
                            self.participantes.remove(&id);
                            self.tras_cambio_roster();
                        }
                    }
                }
                self.registrar(
                    Nivel::Aviso,
                    format!("[Red] Protocolo incompatible (versión {v}) con {peer}."),
                );
                return;
            }
            Err(e) => {
                self.registrar(
                    Nivel::Aviso,
                    format!("[Red] Paquete inválido de {peer}: {e}"),
                );
                return;
            }
        };
        match self.rol {
            Some(Rol::Anfitrion) => self.mensaje_en_anfitrion(peer, msg),
            Some(Rol::Invitado) => self.mensaje_en_invitado(peer, msg),
            None => {}
        }
    }

    fn mensaje_en_anfitrion(&mut self, peer: u64, msg: Message) {
        let id_actual = self
            .participantes
            .values()
            .find(|p| !p.es_anfitrion && p.steam_id == peer)
            .map(|p| p.id);

        if let Some(id) = id_actual {
            match msg {
                Message::State { muted, deafened } => {
                    let mut cambio = false;
                    if let Some(p) = self.participantes.get_mut(&id) {
                        if p.silenciado != muted || p.ensordecido != deafened {
                            p.silenciado = muted;
                            p.ensordecido = deafened;
                            cambio = true;
                        }
                    }
                    if muted || deafened {
                        self.enviar_audio(AudioCmd::Ingest {
                            sender: id,
                            seq: 0,
                            voice: false,
                            data: Vec::new(),
                        });
                    }
                    if cambio {
                        self.tras_cambio_roster();
                    }
                }
                Message::Bye => {
                    let nombre = self
                        .participantes
                        .remove(&id)
                        .map(|p| p.nombre)
                        .unwrap_or_else(|| "Un invitado".to_string());
                    self.enviar_steam(SteamCmd::DisconnectPeer {
                        peer,
                        reason: steam::REASON_LEFT,
                        flush: false,
                    });
                    self.enviar_audio(AudioCmd::Ingest {
                        sender: id,
                        seq: 0,
                        voice: false,
                        data: Vec::new(),
                    });
                    self.tras_cambio_roster();
                    self.registrar(Nivel::Info, format!("[Sala] {nombre} salió de la sala."));
                }
                Message::Audio {
                    sender: _,
                    seq,
                    voice,
                    data,
                } => {
                    let (bloqueado, permitido_id) = match self.participantes.get(&id) {
                        Some(p) => (p.silenciado || p.ensordecido, p.id),
                        None => return,
                    };
                    if voice && bloqueado {
                        return;
                    }
                    if let Some(p) = self.participantes.get_mut(&id) {
                        if voice {
                            p.tramas_voz_rx += 1;
                        }
                        p.ultimo_audio = Some(Instant::now());
                    }
                    let destinos: Vec<u64> = self
                        .participantes
                        .values()
                        .filter(|otro| otro.id != permitido_id && !otro.es_anfitrion)
                        .map(|otro| otro.steam_id)
                        .collect();
                    // El campo `sender` del invitado no se confía: se reescribe
                    // con el número que asignó el anfitrión.
                    self.enviar_audio(AudioCmd::Ingest {
                        sender: permitido_id,
                        seq,
                        voice,
                        data: data.clone(),
                    });
                    if !destinos.is_empty() {
                        let bytes = protocol::encode(&Message::Audio {
                            sender: permitido_id,
                            seq,
                            voice,
                            data,
                        });
                        for destino in destinos {
                            self.enviar_steam(SteamCmd::Send {
                                peer: destino,
                                data: bytes.clone(),
                                reliable: false,
                            });
                        }
                    }
                }
                Message::Ping { nonce } => {
                    self.enviar_mensaje(peer, &Message::Pong { nonce }, false);
                }
                Message::Pong { nonce } => {
                    let ahora = Instant::now();
                    if let Some(p) = self.participantes.get_mut(&id) {
                        if let Some((token, cuando)) = p.ultimo_ping_enviado {
                            if token == nonce {
                                p.ping_app = Some(
                                    ahora
                                        .duration_since(cuando)
                                        .as_millis()
                                        .min(u32::MAX as u128)
                                        as u32,
                                );
                                p.ultimo_ping_enviado = None;
                            }
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        // Conexión todavía sin participante: sólo se admite HELLO.
        let Message::Hello { name, pin } = msg else {
            return;
        };
        if self.fase != Fase::EnSala {
            self.enviar_rechazo(peer, RejectCode::RoomClosed, "La sala ya está cerrada.");
            return;
        }
        if self.bloqueados.contains(&peer) {
            self.enviar_rechazo(peer, RejectCode::Blocked, "Estás bloqueado en esta sala.");
            self.pendientes.remove(&peer);
            self.enviar_steam(SteamCmd::DisconnectPeer {
                peer,
                reason: steam::REASON_BLOCKED,
                flush: true,
            });
            return;
        }
        if self.participantes.len() >= MAX_PARTICIPANTS {
            self.enviar_rechazo(
                peer,
                RejectCode::Full,
                "La sala está llena (16 participantes).",
            );
            self.pendientes.remove(&peer);
            self.enviar_steam(SteamCmd::DisconnectPeer {
                peer,
                reason: steam::REASON_LEFT,
                flush: true,
            });
            self.registrar(Nivel::Aviso, "[Sala] Entrada rechazada: sala llena.");
            return;
        }
        if pin != self.pin_sala {
            self.enviar_rechazo(peer, RejectCode::BadPin, "PIN incorrecto.");
            self.pendientes.remove(&peer);
            self.enviar_steam(SteamCmd::DisconnectPeer {
                peer,
                reason: steam::REASON_LEFT,
                flush: true,
            });
            self.registrar(Nivel::Aviso, "[Sala] Entrada rechazada: PIN incorrecto.");
            return;
        }

        let nombre = limpiar_nombre(&name, "Invitado");
        let pendiente = self.pendientes.remove(&peer).unwrap_or(Pendiente {
            relay: false,
            vport: 0,
            conectado: Instant::now(),
        });
        let mut id = self.siguiente_id.max(2);
        let mut intentos = 0;
        while self.participantes.contains_key(&id) && intentos < 64 {
            id = id.wrapping_add(1).max(2);
            intentos += 1;
        }
        self.siguiente_id = id.wrapping_add(1).max(2);
        self.participantes.insert(
            id,
            Participante {
                id,
                steam_id: peer,
                nombre: nombre.clone(),
                es_anfitrion: false,
                silenciado: false,
                ensordecido: false,
                unido: Instant::now(),
                relay: Some(pendiente.relay),
                vport: Some(pendiente.vport),
                ping_transporte: None,
                ping_app: None,
                ultimo_ping_enviado: None,
                tramas_voz_rx: 0,
                tramas_voz_tx: 0,
                ultimo_audio: None,
            },
        );
        let bienvenida = Message::Welcome {
            your_id: id,
            host_id: self.mi_id,
            room_name: self.nombre_sala.clone(),
        };
        self.enviar_mensaje(peer, &bienvenida, true);
        self.tras_cambio_roster();
        self.avisar(Nivel::Ok, format!("{nombre} entró en la sala."));
    }

    fn mensaje_en_invitado(&mut self, peer: u64, msg: Message) {
        if Some(peer) != self.host_steam_id {
            return;
        }
        match msg {
            Message::Welcome {
                your_id,
                host_id,
                room_name,
            } => {
                if self.fase != Fase::Uniendo || your_id == 0 || host_id == 0 || your_id == host_id
                {
                    return;
                }
                self.mi_id = your_id;
                self.host_id = host_id;
                self.nombre_sala = room_name;
                self.sala_con_pin = !self.pin_intento.is_empty();
                self.unirse_desde = None;
                self.saludo_enviado = None;
                self.roster_inicial = false;
                self.participantes.clear();
                let host_steam = self.host_steam_id.unwrap_or(0);
                self.participantes.insert(
                    host_id,
                    Participante {
                        id: host_id,
                        steam_id: host_steam,
                        nombre: "Anfitrión".to_string(),
                        es_anfitrion: true,
                        silenciado: false,
                        ensordecido: false,
                        unido: Instant::now(),
                        relay: self.enlace_host.relay,
                        vport: self.enlace_host.vport,
                        ping_transporte: self.enlace_host.ping_transporte_ms,
                        ping_app: None,
                        ultimo_ping_enviado: None,
                        tramas_voz_rx: 0,
                        tramas_voz_tx: 0,
                        ultimo_audio: None,
                    },
                );
                self.participantes.insert(
                    your_id,
                    Participante {
                        id: your_id,
                        steam_id: self.mi_steam_id.unwrap_or(0),
                        nombre: self.mi_nombre.clone(),
                        es_anfitrion: false,
                        silenciado: self.muteado,
                        ensordecido: self.ensordecido,
                        unido: Instant::now(),
                        relay: None,
                        vport: None,
                        ping_transporte: None,
                        ping_app: None,
                        ultimo_ping_enviado: None,
                        tramas_voz_rx: 0,
                        tramas_voz_tx: 0,
                        ultimo_audio: None,
                    },
                );
                self.poner_fase(Fase::EnSala);
                let ids: Vec<u32> = self.participantes.keys().copied().collect();
                self.enviar_audio(AudioCmd::ResetPlayback);
                self.enviar_audio(AudioCmd::SetMuted(self.muteado));
                self.enviar_audio(AudioCmd::SetDeafened(self.ensordecido));
                self.enviar_audio(AudioCmd::SetInRoom(true));
                self.enviar_audio(AudioCmd::SetRoster(ids));
                if let Some(host) = self.host_steam_id {
                    self.enviar_mensaje(
                        host,
                        &Message::State {
                            muted: self.muteado,
                            deafened: self.ensordecido,
                        },
                        true,
                    );
                }
                self.ultimo_ping = Instant::now() - PING_INTERVAL;
                self.avisar(
                    Nivel::Ok,
                    format!("Estás dentro de «{}».", self.nombre_sala),
                );
            }
            Message::Reject { code, reason } => {
                if self.fase != Fase::Uniendo && self.fase != Fase::EnSala {
                    return;
                }
                let texto = match code {
                    RejectCode::BadPin => "PIN incorrecto.".to_string(),
                    RejectCode::Full => "La sala está llena.".to_string(),
                    RejectCode::Kicked => "Te expulsaron de la sala.".to_string(),
                    RejectCode::Blocked => "Estás bloqueado en esta sala.".to_string(),
                    RejectCode::BadVersion => {
                        "La versión de VozLink no coincide con la del anfitrión.".to_string()
                    }
                    RejectCode::RoomClosed => "La sala ya no está abierta.".to_string(),
                    RejectCode::BadName => {
                        if reason.is_empty() {
                            "El anfitrión rechazó tu nombre.".to_string()
                        } else {
                            reason
                        }
                    }
                    RejectCode::Generic => {
                        if reason.is_empty() {
                            "El anfitrión rechazó la entrada.".to_string()
                        } else {
                            reason
                        }
                    }
                };
                self.enviar_steam(SteamCmd::CloseAll {
                    reason: steam::REASON_LEFT,
                    flush: false,
                });
                self.limpiar_sesion();
                self.avisar(Nivel::Error, texto);
            }
            Message::Roster { participants } => self.aplicar_roster_invitado(participants),
            Message::Audio {
                sender,
                seq,
                voice,
                data,
            } => {
                if self.fase != Fase::EnSala || sender == self.mi_id {
                    return;
                }
                if !self.participantes.contains_key(&sender) {
                    return;
                }
                if let Some(p) = self.participantes.get_mut(&sender) {
                    if voice {
                        p.tramas_voz_rx += 1;
                    }
                    p.ultimo_audio = Some(Instant::now());
                }
                self.enviar_audio(AudioCmd::Ingest {
                    sender,
                    seq,
                    voice,
                    data,
                });
            }
            Message::RoomClosed | Message::Bye => {
                if self.fase == Fase::Uniendo || self.fase == Fase::EnSala {
                    self.enviar_steam(SteamCmd::CloseAll {
                        reason: steam::REASON_ROOM_CLOSED,
                        flush: false,
                    });
                    self.limpiar_sesion();
                    self.avisar(Nivel::Info, "El anfitrión cerró la sala.");
                }
            }
            Message::Ping { nonce } => {
                if let Some(host) = self.host_steam_id {
                    self.enviar_mensaje(host, &Message::Pong { nonce }, false);
                }
            }
            Message::Pong { nonce } => {
                if let Some((token, cuando)) = self.ping_host_pendiente {
                    if token == nonce {
                        let rtt = Instant::now()
                            .duration_since(cuando)
                            .as_millis()
                            .min(u32::MAX as u128) as u32;
                        self.enlace_host.ping_ms = Some(rtt);
                        if self.host_id != 0 {
                            if let Some(h) = self.participantes.get_mut(&self.host_id) {
                                h.ping_app = Some(rtt);
                            }
                        }
                        self.ping_host_pendiente = None;
                    }
                }
            }
            _ => {}
        }
    }

    fn aplicar_roster_invitado(&mut self, participantes: Vec<RosterEntry>) {
        if self.fase != Fase::EnSala {
            return;
        }
        let mi_id = self.mi_id;
        if !participantes.iter().any(|p| p.id == mi_id) {
            self.enviar_steam(SteamCmd::CloseAll {
                reason: steam::REASON_KICKED,
                flush: false,
            });
            self.limpiar_sesion();
            self.avisar(Nivel::Aviso, "Ya no estás en la sala.");
            return;
        }

        let antiguos: HashMap<u32, String> = self
            .participantes
            .iter()
            .map(|(id, p)| (*id, p.nombre.clone()))
            .collect();
        let host_steam = self.host_steam_id.unwrap_or(0);
        let mi_steam = self.mi_steam_id.unwrap_or(0);
        let mut nuevos: HashMap<u32, Participante> = HashMap::new();
        for entrada in &participantes {
            let viejo = self.participantes.get(&entrada.id);
            let es_mi = entrada.id == mi_id;
            let es_host = entrada.is_host;
            let steam_id = if es_host {
                host_steam
            } else if es_mi {
                mi_steam
            } else {
                viejo.map(|v| v.steam_id).unwrap_or(0)
            };
            let (relay, vport, ping_transporte) = if es_host {
                (
                    self.enlace_host.relay,
                    self.enlace_host.vport,
                    self.enlace_host.ping_transporte_ms,
                )
            } else {
                (
                    viejo.and_then(|v| v.relay),
                    viejo.and_then(|v| v.vport),
                    viejo.and_then(|v| v.ping_transporte),
                )
            };
            let nombre = if es_mi {
                self.mi_nombre.clone()
            } else {
                entrada.name.clone()
            };
            nuevos.insert(
                entrada.id,
                Participante {
                    id: entrada.id,
                    steam_id,
                    nombre,
                    es_anfitrion: es_host,
                    silenciado: if es_mi { self.muteado } else { entrada.muted },
                    ensordecido: if es_mi {
                        self.ensordecido
                    } else {
                        entrada.deafened
                    },
                    unido: viejo.map(|v| v.unido).unwrap_or_else(Instant::now),
                    relay,
                    vport,
                    ping_transporte,
                    ping_app: viejo.and_then(|v| v.ping_app),
                    ultimo_ping_enviado: viejo.and_then(|v| v.ultimo_ping_enviado),
                    tramas_voz_rx: viejo.map(|v| v.tramas_voz_rx).unwrap_or(0),
                    tramas_voz_tx: viejo.map(|v| v.tramas_voz_tx).unwrap_or(0),
                    ultimo_audio: viejo.and_then(|v| v.ultimo_audio),
                },
            );
        }

        // Avisos de entradas y salidas ajenas. En el primer roster el
        // anfitrión todavía se llama «Anfitrión» y el invitado sólo se conoce
        // a sí mismo y a él; no se anuncia nada.
        let primer_roster = !self.roster_inicial;
        self.roster_inicial = true;
        if !primer_roster {
            for (id, p) in &nuevos {
                if *id != mi_id && !antiguos.contains_key(id) {
                    self.registrar(
                        Nivel::Info,
                        format!("[Sala] {} entró en la sala.", p.nombre),
                    );
                }
            }
            for (id, nombre) in &antiguos {
                if *id != mi_id && !nuevos.contains_key(id) {
                    self.registrar(Nivel::Info, format!("[Sala] {nombre} salió de la sala."));
                }
            }
        }

        self.participantes = nuevos;
        let ids: Vec<u32> = self.participantes.keys().copied().collect();
        self.enviar_audio(AudioCmd::SetRoster(ids));
    }

    // --- Eventos de audio -----------------------------------------------------

    pub(crate) fn procesar_audio(&mut self, ev: AudioEvent) {
        match ev {
            AudioEvent::Log(texto) => {
                self.registrar(Nivel::Info, texto);
            }
            AudioEvent::Frame { seq, voice, data } => {
                if self.fase != Fase::EnSala || self.mi_id == 0 {
                    return;
                }
                let Some(rol) = self.rol else {
                    return;
                };
                match rol {
                    Rol::Anfitrion => {
                        let destinos: Vec<u64> = self
                            .participantes
                            .values()
                            .filter(|p| !p.es_anfitrion)
                            .map(|p| p.steam_id)
                            .collect();
                        if destinos.is_empty() {
                            return;
                        }
                        let bytes = protocol::encode(&Message::Audio {
                            sender: self.mi_id,
                            seq,
                            voice,
                            data,
                        });
                        for peer in destinos {
                            self.enviar_steam(SteamCmd::Send {
                                peer,
                                data: bytes.clone(),
                                reliable: false,
                            });
                        }
                    }
                    Rol::Invitado => {
                        let Some(host) = self.host_steam_id else {
                            return;
                        };
                        let bytes = protocol::encode(&Message::Audio {
                            sender: self.mi_id,
                            seq,
                            voice,
                            data,
                        });
                        self.enviar_steam(SteamCmd::Send {
                            peer: host,
                            data: bytes,
                            reliable: false,
                        });
                    }
                }
                if voice {
                    if let Some(yo) = self.participantes.get_mut(&self.mi_id) {
                        yo.tramas_voz_tx += 1;
                        yo.ultimo_audio = Some(Instant::now());
                    }
                }
            }
        }
    }

    // --- Órdenes de la interfaz -----------------------------------------------

    pub(crate) fn procesar_cmd(&mut self, cmd: CoreCmd) {
        match cmd {
            CoreCmd::CrearSala { nombre, sala, pin } => self.cmd_crear_sala(nombre, sala, pin),
            CoreCmd::UnirseSala {
                nombre,
                codigo,
                pin,
                forzar_relay,
            } => self.cmd_unirse(nombre, codigo, pin, forzar_relay),
            CoreCmd::SalirDeSala => match (self.fase, self.rol) {
                (Fase::EnSala, Some(Rol::Anfitrion)) => self.anfitrion_cerrar_sala(),
                (Fase::EnSala, Some(Rol::Invitado)) => {
                    self.invitado_salir(Some("Saliste de la sala."))
                }
                (Fase::Uniendo, _) => {
                    self.enviar_steam(SteamCmd::CloseAll {
                        reason: steam::REASON_LEFT,
                        flush: false,
                    });
                    self.limpiar_sesion();
                    self.avisar(Nivel::Info, "Se canceló la conexión.");
                }
                _ => {}
            },
            CoreCmd::Expulsar { id } => self.cmd_expulsar(id, false),
            CoreCmd::Bloquear { id } => self.cmd_expulsar(id, true),
            CoreCmd::Desbloquear { steam_id } => {
                if self.bloqueados.remove(&steam_id) {
                    self.enviar_steam(SteamCmd::SetBlocked {
                        peer: steam_id,
                        blocked: false,
                    });
                    self.registrar(
                        Nivel::Info,
                        format!("[Sala] Desbloqueado {}.", encode_room_code(steam_id)),
                    );
                }
            }
            CoreCmd::CambiarSilencio(m) => self.cmd_silencio(m),
            CoreCmd::CambiarSordera(d) => self.cmd_sordera(d),
            CoreCmd::AjustarGananciaMicro(v) => self.enviar_audio(AudioCmd::SetMicGain(v)),
            CoreCmd::AjustarVolumenGeneral(v) => {
                self.enviar_audio(AudioCmd::SetMasterVolume(v));
            }
            CoreCmd::AjustarPuertaRuido(v) => self.enviar_audio(AudioCmd::SetGateThreshold(v)),
            CoreCmd::AjustarVolumenPeer { id, volumen } => {
                if id != self.mi_id {
                    self.enviar_audio(AudioCmd::SetPeerVolume {
                        id,
                        volume: volumen,
                    });
                }
            }
            CoreCmd::ElegirMicrofono(sel) => self.enviar_audio(AudioCmd::SetInputDevice(sel)),
            CoreCmd::ElegirAltavoz(sel) => self.enviar_audio(AudioCmd::SetOutputDevice(sel)),
            CoreCmd::RefrescarDispositivos => self.enviar_audio(AudioCmd::RefreshDevices),
            CoreCmd::DescartarAviso => {
                self.aviso_hasta = None;
                self.aviso = None;
            }
            CoreCmd::LimpiarRegistro => {
                self.registro.clear();
            }
            CoreCmd::Apagar => self.cmd_apagar(),
        }
    }

    fn cmd_crear_sala(&mut self, nombre: String, sala: String, pin: String) {
        if self.fase != Fase::Lobby {
            return;
        }
        if !self.steam_listo {
            self.avisar(
                Nivel::Aviso,
                "Steam aún se está iniciando; espera un momento.",
            );
            return;
        }
        let Some(mi_steam) = self.mi_steam_id else {
            return;
        };
        self.enviar_steam(SteamCmd::CloseAll {
            reason: steam::REASON_LEFT,
            flush: false,
        });
        self.mi_nombre = limpiar_nombre(&nombre, "Anfitrión");
        self.nombre_sala = limpiar_sala(&sala);
        self.pin_sala = limpiar_pin(&pin);
        self.sala_con_pin = !self.pin_sala.is_empty();
        self.rol = Some(Rol::Anfitrion);
        self.mi_id = 1;
        self.host_id = 1;
        self.siguiente_id = 2;
        self.host_steam_id = Some(mi_steam);
        self.codigo_objetivo = None;
        self.unirse_desde = None;
        self.saludo_enviado = None;
        self.pendientes.clear();
        self.participantes.clear();
        self.enlace_host = EnlaceVista::default();
        self.participantes.insert(
            1,
            Participante {
                id: 1,
                steam_id: mi_steam,
                nombre: self.mi_nombre.clone(),
                es_anfitrion: true,
                silenciado: self.muteado,
                ensordecido: self.ensordecido,
                unido: Instant::now(),
                relay: None,
                vport: None,
                ping_transporte: None,
                ping_app: None,
                ultimo_ping_enviado: None,
                tramas_voz_rx: 0,
                tramas_voz_tx: 0,
                ultimo_audio: None,
            },
        );
        self.poner_fase(Fase::EnSala);
        self.enviar_audio(AudioCmd::ResetPlayback);
        self.enviar_audio(AudioCmd::SetMuted(self.muteado));
        self.enviar_audio(AudioCmd::SetDeafened(self.ensordecido));
        self.enviar_audio(AudioCmd::SetInRoom(true));
        self.enviar_audio(AudioCmd::SetRoster(vec![1]));
        self.ultimo_ping = Instant::now() - PING_INTERVAL;
        let codigo = encode_room_code(mi_steam);
        let con_pin = if self.pin_sala.is_empty() {
            String::new()
        } else {
            " con PIN".to_string()
        };
        self.registrar(
            Nivel::Info,
            format!("[Sala] Sala «{}» creada{con_pin}.", self.nombre_sala),
        );
        self.avisar(
            Nivel::Ok,
            format!("Sala creada. Comparte el código {codigo}."),
        );
    }

    fn cmd_unirse(&mut self, nombre: String, codigo: String, pin: String, forzar_relay: bool) {
        if self.fase != Fase::Lobby {
            return;
        }
        if !self.steam_listo {
            self.avisar(
                Nivel::Aviso,
                "Steam aún se está iniciando; espera un momento.",
            );
            return;
        }
        let id = match decode_room_code(&codigo) {
            Ok(id) => id,
            Err(e) => {
                self.avisar(Nivel::Error, e);
                return;
            }
        };
        if !is_anon_game_server(id) {
            self.avisar(
                Nivel::Error,
                "Ese código no corresponde a una sala de VozLink.",
            );
            return;
        }
        if Some(id) == self.mi_steam_id {
            self.avisar(
                Nivel::Error,
                "Ese es el código de tu propio proceso; no puedes unirte a ti mismo.",
            );
            return;
        }
        self.mi_nombre = limpiar_nombre(&nombre, "Invitado");
        self.pin_intento = limpiar_pin(&pin);
        self.host_steam_id = Some(id);
        self.codigo_objetivo = Some(encode_room_code(id));
        self.rol = Some(Rol::Invitado);
        self.mi_id = 0;
        self.host_id = 0;
        self.siguiente_id = 2;
        self.nombre_sala.clear();
        self.pin_sala.clear();
        self.sala_con_pin = false;
        self.pendientes.clear();
        self.participantes.clear();
        self.enlace_host = EnlaceVista::default();
        self.ping_host_pendiente = None;
        self.roster_inicial = false;
        self.unirse_desde = Some(Instant::now());
        self.saludo_enviado = None;
        self.poner_fase(Fase::Uniendo);
        self.enviar_audio(AudioCmd::ResetPlayback);
        self.enviar_audio(AudioCmd::SetMuted(self.muteado));
        self.enviar_audio(AudioCmd::SetDeafened(self.ensordecido));
        self.enviar_steam(SteamCmd::CloseAll {
            reason: steam::REASON_LEFT,
            flush: false,
        });
        self.enviar_steam(SteamCmd::Connect {
            peer: id,
            relay_only: forzar_relay,
        });
        self.registrar(
            Nivel::Info,
            format!(
                "[Sala] Conectando a {}{}…",
                self.codigo_objetivo.as_deref().unwrap_or(""),
                if forzar_relay {
                    " (sólo relay SDR)"
                } else {
                    ""
                }
            ),
        );
        self.avisar(Nivel::Info, "Conectando a la sala…");
    }

    fn cmd_expulsar(&mut self, id: u32, bloquear: bool) {
        if self.rol != Some(Rol::Anfitrion) || self.fase != Fase::EnSala || id == self.mi_id {
            return;
        }
        let Some(p) = self.participantes.get(&id) else {
            return;
        };
        if p.es_anfitrion {
            return;
        }
        let peer = p.steam_id;
        let nombre = p.nombre.clone();
        if bloquear {
            self.bloqueados.insert(peer);
            self.enviar_steam(SteamCmd::SetBlocked {
                peer,
                blocked: true,
            });
            self.enviar_rechazo(
                peer,
                RejectCode::Blocked,
                "Fuiste expulsado y bloqueado de esta sala.",
            );
        } else {
            self.enviar_rechazo(peer, RejectCode::Kicked, "Te expulsaron de la sala.");
        }
        self.participantes.remove(&id);
        self.enviar_steam(SteamCmd::DisconnectPeer {
            peer,
            reason: if bloquear {
                steam::REASON_BLOCKED
            } else {
                steam::REASON_KICKED
            },
            flush: true,
        });
        self.enviar_audio(AudioCmd::Ingest {
            sender: id,
            seq: 0,
            voice: false,
            data: Vec::new(),
        });
        self.tras_cambio_roster();
        if bloquear {
            self.avisar(Nivel::Aviso, format!("{nombre} fue expulsado y bloqueado."));
        } else {
            self.avisar(Nivel::Aviso, format!("{nombre} fue expulsado."));
        }
    }

    fn cmd_silencio(&mut self, m: bool) {
        if self.muteado == m {
            return;
        }
        self.muteado = m;
        if !self.ensordecido {
            self.muteado_previo = m;
        }
        self.enviar_audio(AudioCmd::SetMuted(m));
        self.sincronizar_estado_propio();
    }

    fn cmd_sordera(&mut self, d: bool) {
        if self.ensordecido == d {
            return;
        }
        if d {
            self.muteado_previo = self.muteado;
            self.ensordecido = true;
            self.muteado = true;
        } else {
            self.ensordecido = false;
            self.muteado = self.muteado_previo;
        }
        self.enviar_audio(AudioCmd::SetDeafened(self.ensordecido));
        self.enviar_audio(AudioCmd::SetMuted(self.muteado));
        self.sincronizar_estado_propio();
    }

    fn cmd_apagar(&mut self) {
        if self.fase == Fase::EnSala {
            match self.rol {
                Some(Rol::Anfitrion) => {
                    let invitados: Vec<u64> = self
                        .participantes
                        .values()
                        .filter(|p| !p.es_anfitrion)
                        .map(|p| p.steam_id)
                        .collect();
                    for peer in invitados {
                        self.enviar_mensaje(peer, &Message::RoomClosed, true);
                    }
                }
                Some(Rol::Invitado) => {
                    if let Some(host) = self.host_steam_id {
                        self.enviar_mensaje(host, &Message::Bye, true);
                    }
                }
                None => {}
            }
        }
        self.enviar_steam(SteamCmd::CloseAll {
            reason: steam::REASON_LEFT,
            flush: true,
        });
        self.enviar_audio(AudioCmd::SetInRoom(false));
        self.enviar_audio(AudioCmd::ResetPlayback);
        self.enviar_audio(AudioCmd::Shutdown);
        self.enviar_steam(SteamCmd::Shutdown);
        self.apagar = true;
    }

    // --- Tiempo ----------------------------------------------------------------

    fn enviar_pings(&mut self, ahora: Instant) {
        self.nonce = self.nonce.wrapping_add(1);
        let token = self.nonce;
        match self.rol {
            Some(Rol::Anfitrion) => {
                let bytes = protocol::encode(&Message::Ping { nonce: token });
                let destinos: Vec<(u32, u64)> = self
                    .participantes
                    .values()
                    .filter(|p| !p.es_anfitrion)
                    .map(|p| (p.id, p.steam_id))
                    .collect();
                for (id, peer) in destinos {
                    if let Some(p) = self.participantes.get_mut(&id) {
                        p.ultimo_ping_enviado = Some((token, ahora));
                    }
                    self.enviar_steam(SteamCmd::Send {
                        peer,
                        data: bytes.clone(),
                        reliable: false,
                    });
                }
            }
            Some(Rol::Invitado) if self.mi_id != 0 => {
                if let Some(host) = self.host_steam_id {
                    self.ping_host_pendiente = Some((token, ahora));
                    let bytes = protocol::encode(&Message::Ping { nonce: token });
                    self.enviar_steam(SteamCmd::Send {
                        peer: host,
                        data: bytes,
                        reliable: false,
                    });
                }
            }
            Some(Rol::Invitado) => {}
            None => {}
        }
    }

    // --- Tiempo ----------------------------------------------------------------

    /// Avanza los temporizadores. El envoltorio la llama cada ~10 ms.
    pub(crate) fn tick(&mut self, ahora: Instant) {
        if self.apagar {
            return;
        }
        if self.aviso_hasta.is_some_and(|t| ahora >= t) {
            self.aviso_hasta = None;
            self.aviso = None;
        }

        if self.fase == Fase::Uniendo {
            if let Some(desde) = self.unirse_desde {
                if ahora.duration_since(desde) >= JOIN_TIMEOUT {
                    self.fallo_union(
                        "No se pudo conectar a la sala (tiempo agotado). Comprueba el código y tu conexión.",
                    );
                    return;
                }
            }
            if let Some(desde) = self.saludo_enviado {
                if ahora.duration_since(desde) >= HANDSHAKE_TIMEOUT {
                    self.fallo_union(
                        "El anfitrión no respondió. Comprueba el código e inténtalo de nuevo.",
                    );
                    return;
                }
            }
        }

        if self.rol == Some(Rol::Anfitrion) && !self.pendientes.is_empty() {
            let vencidos: Vec<u64> = self
                .pendientes
                .iter()
                .filter(|(_, p)| ahora.duration_since(p.conectado) >= PENDING_TIMEOUT)
                .map(|(peer, _)| *peer)
                .collect();
            for peer in vencidos {
                self.pendientes.remove(&peer);
                self.enviar_steam(SteamCmd::DisconnectPeer {
                    peer,
                    reason: 0,
                    flush: false,
                });
            }
        }

        if self.fase == Fase::EnSala && ahora.duration_since(self.ultimo_ping) >= PING_INTERVAL {
            self.ultimo_ping = ahora;
            self.enviar_pings(ahora);
        }
    }
}

#[cfg(test)]
mod pruebas;
