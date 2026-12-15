//! Pruebas deterministas de la máquina de estados del núcleo.
//!
//! Sustituyen Steam por una red falsa en memoria y el hilo de audio por una
//! lista de efectos. No hace falta Internet, ni dispositivos, ni esperar
//! timeouts: el reloj se pasa como parámetro a `tick`.

use super::*;
use crate::code::PREFIJO_ANON_GAMESERVER;
use std::collections::VecDeque;

const HOST: u64 = PREFIJO_ANON_GAMESERVER | 0x0000_0000_0001;
const GUEST: u64 = PREFIJO_ANON_GAMESERVER | 0x0000_0000_0002;

fn id_anon(n: u64) -> u64 {
    PREFIJO_ANON_GAMESERVER | n
}

struct NodoRed {
    steam_id: u64,
    estado: EstadoSala,
    audio: Vec<AudioCmd>,
}

#[derive(Default)]
struct RedFalsa {
    nodos: Vec<NodoRed>,
    enlaces: HashSet<(u64, u64)>,
    pendientes: VecDeque<(u64, SteamEvent)>,
    apagados: Vec<u64>,
}

impl RedFalsa {
    fn agregar(&mut self, steam_id: u64) -> usize {
        let mut estado = EstadoSala::nueva();
        estado.procesar_steam(SteamEvent::LoggedOn { id: steam_id });
        self.nodos.push(NodoRed {
            steam_id,
            estado,
            audio: Vec::new(),
        });
        self.nodos.len() - 1
    }

    fn indice(&self, steam_id: u64) -> Option<usize> {
        self.nodos.iter().position(|n| n.steam_id == steam_id)
    }

    fn codigo(&self, idx: usize) -> String {
        encode_room_code(self.nodos[idx].steam_id)
    }

    /// Recoge los efectos de un nodo: el audio se guarda para inspeccionarlo y
    /// los comandos de Steam se aplican a la red falsa.
    fn recoger(&mut self, idx: usize) {
        let audio = self.nodos[idx].estado.tomar_audio();
        self.nodos[idx].audio.extend(audio);
        let cmds = self.nodos[idx].estado.tomar_steam();
        for cmd in cmds {
            self.aplicar_steam(idx, cmd);
        }
    }

    fn aplicar_steam(&mut self, idx: usize, cmd: SteamCmd) {
        let yo = self.nodos[idx].steam_id;
        match cmd {
            SteamCmd::Send { peer, data, .. } => {
                // Como en Steam real: sin conexión activa el mensaje se pierde.
                if !self.enlaces.contains(&(yo, peer)) {
                    return;
                }
                if self.indice(peer).is_some() {
                    self.pendientes
                        .push_back((peer, SteamEvent::Message { peer: yo, data }));
                }
            }
            SteamCmd::Connect { peer, relay_only } => {
                let Some(destino) = self.indice(peer) else {
                    return;
                };
                let alli = self.nodos[destino].steam_id;
                let vport = if relay_only {
                    steam::VPORT_RELAY
                } else {
                    steam::VPORT_DIRECTO
                };
                if self.enlaces.remove(&(yo, alli)) {
                    self.enlaces.remove(&(alli, yo));
                    self.pendientes.push_back((
                        alli,
                        SteamEvent::PeerDisconnected {
                            peer: yo,
                            reason: steam::REASON_LEFT,
                        },
                    ));
                }
                self.enlaces.insert((yo, alli));
                self.enlaces.insert((alli, yo));
                self.pendientes.push_back((
                    yo,
                    SteamEvent::PeerConnected {
                        peer: alli,
                        relay: relay_only,
                        vport,
                    },
                ));
                self.pendientes.push_back((
                    alli,
                    SteamEvent::PeerConnected {
                        peer: yo,
                        relay: relay_only,
                        vport,
                    },
                ));
            }
            SteamCmd::DisconnectPeer { peer, reason, .. } => {
                let habia = self.enlaces.remove(&(yo, peer));
                self.enlaces.remove(&(peer, yo));
                if habia {
                    self.pendientes
                        .push_back((peer, SteamEvent::PeerDisconnected { peer: yo, reason }));
                }
            }
            SteamCmd::CloseAll { reason, .. } => {
                let mut otros: Vec<u64> = self
                    .enlaces
                    .iter()
                    .filter_map(|(a, b)| {
                        if *a == yo {
                            Some(*b)
                        } else if *b == yo {
                            Some(*a)
                        } else {
                            None
                        }
                    })
                    .collect();
                otros.sort_unstable();
                otros.dedup();
                self.enlaces.retain(|(a, b)| *a != yo && *b != yo);
                for otro in otros {
                    self.pendientes
                        .push_back((otro, SteamEvent::PeerDisconnected { peer: yo, reason }));
                }
            }
            SteamCmd::SetBlocked { .. } => {}
            SteamCmd::Shutdown => self.apagados.push(yo),
        }
    }

    /// Entrega los eventos pendientes hasta que la red quede en silencio.
    fn procesar_todo(&mut self) {
        let mut pasos = 0usize;
        while let Some((destino, evento)) = self.pendientes.pop_front() {
            let Some(idx) = self.indice(destino) else {
                continue;
            };
            self.nodos[idx].estado.procesar_steam(evento);
            self.recoger(idx);
            pasos += 1;
            assert!(
                pasos < 20_000,
                "la red falsa no converge (¿bucle de mensajes?)"
            );
        }
    }

    fn mandar(&mut self, idx: usize, cmd: CoreCmd) {
        self.nodos[idx].estado.procesar_cmd(cmd);
        self.recoger(idx);
        self.procesar_todo();
    }

    fn tick(&mut self, idx: usize, ahora: Instant) {
        self.nodos[idx].estado.tick(ahora);
        self.recoger(idx);
        self.procesar_todo();
    }

    fn aviso(&self, idx: usize) -> &str {
        self.nodos[idx]
            .estado
            .aviso
            .as_ref()
            .map(|a| a.texto.as_str())
            .unwrap_or("")
    }
}

fn crear_sala(red: &mut RedFalsa, host: usize, pin: &str) {
    red.mandar(
        host,
        CoreCmd::CrearSala {
            nombre: "Ana".into(),
            sala: "Sala de prueba".into(),
            pin: pin.into(),
        },
    );
}

fn unirse_como(
    red: &mut RedFalsa,
    guest: usize,
    host: usize,
    nombre: &str,
    pin: &str,
    relay: bool,
) {
    let codigo = red.codigo(host);
    red.mandar(
        guest,
        CoreCmd::UnirseSala {
            nombre: nombre.into(),
            codigo,
            pin: pin.into(),
            forzar_relay: relay,
        },
    );
}

fn red_con_anfitrion(pin: &str) -> (RedFalsa, usize) {
    let mut red = RedFalsa::default();
    let host = red.agregar(HOST);
    crear_sala(&mut red, host, pin);
    (red, host)
}

fn red_con_invitado(pin: &str) -> (RedFalsa, usize, usize) {
    let (mut red, host) = red_con_anfitrion(pin);
    let guest = red.agregar(GUEST);
    unirse_como(&mut red, guest, host, "Beto", pin, false);
    (red, host, guest)
}

fn mi_id(red: &RedFalsa, idx: usize) -> u32 {
    red.nodos[idx].estado.mi_id
}

fn participa(red: &RedFalsa, idx: usize, steam_id: u64) -> bool {
    red.nodos[idx]
        .estado
        .participantes
        .values()
        .any(|p| p.steam_id == steam_id)
}

// ============================================================================
// Lobby, sala y roster
// ============================================================================

#[test]
fn la_vista_inicial_esta_en_el_lobby() {
    let estado = EstadoSala::nueva();
    let audio = AudioShared::inicial();
    let vista = estado.vista(&audio, &HashSet::new(), 0);
    assert_eq!(vista.fase, Fase::Lobby);
    assert_eq!(vista.steam, SteamUi::Starting);
    assert!(vista.participantes.is_empty());
    assert!(!vista.sala_con_pin);
    assert!(!vista.hablando_yo);
}

#[test]
fn la_vista_refleja_roster_codigo_y_silencio_propio() {
    let (mut red, host, guest) = red_con_invitado("1234");
    red.mandar(guest, CoreCmd::CambiarSilencio(true));
    let mut audio = AudioShared::inicial();
    audio.in_room = true;
    audio.gate_open = true;
    audio.muted = true;
    let activos: HashSet<u32> = [mi_id(&red, host)].into_iter().collect();
    let vista = red.nodos[guest].estado.vista(&audio, &activos, 5);

    assert_eq!(vista.fase, Fase::EnSala);
    assert_eq!(vista.rol, Some(Rol::Invitado));
    assert_eq!(vista.participantes.len(), 2);
    assert_eq!(vista.nombre_sala, "Sala de prueba");
    assert!(vista.sala_con_pin);
    assert!(vista.codigo_sala.is_some());
    assert_eq!(vista.descartes_buffer, 5);
    let yo = vista.participantes.iter().find(|p| p.es_yo).expect("yo");
    assert!(yo.silenciado);
    assert!(!vista.hablando_yo, "el micrófono propio está silenciado");
    let host_vista = vista
        .participantes
        .iter()
        .find(|p| p.es_anfitrion)
        .expect("anfitrión");
    assert!(host_vista.hablando);
    assert_eq!(host_vista.vport, Some(0));
    assert_eq!(vista.enlace_propio.as_ref().and_then(|e| e.vport), Some(0));
}

#[test]
fn estado_inicial_esta_en_el_lobby() {
    let estado = EstadoSala::nueva();
    assert_eq!(estado.fase, Fase::Lobby);
    assert_eq!(estado.steam_ui, SteamUi::Starting);
    assert!(estado.participantes.is_empty());
    assert!(estado.steam_cmd.is_empty());
    assert!(estado.audio_cmd.is_empty());
}

#[test]
fn crear_sala_convierte_al_nodo_en_anfitrion() {
    let (red, host) = red_con_anfitrion("");
    let estado = &red.nodos[host].estado;

    assert_eq!(estado.fase, Fase::EnSala);
    assert_eq!(estado.rol, Some(Rol::Anfitrion));
    assert_eq!(estado.mi_id, 1);
    assert_eq!(estado.participantes.len(), 1);
    assert_eq!(red.codigo(host), encode_room_code(HOST));
    assert!(estado.aviso.is_some());

    // El audio recibe la orden de entrar en la sala con el roster inicial.
    assert!(red.nodos[host]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::SetInRoom(true))));
    assert!(red.nodos[host]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::SetRoster(ids) if ids == &vec![1])));
}

#[test]
fn sin_steam_listo_no_se_puede_crear_sala() {
    let mut estado = EstadoSala::nueva();
    estado.procesar_cmd(CoreCmd::CrearSala {
        nombre: "Ana".into(),
        sala: "Sala".into(),
        pin: String::new(),
    });
    assert_eq!(estado.fase, Fase::Lobby);
    let texto = estado.aviso.as_ref().expect("aviso").texto.clone();
    assert!(texto.contains("Steam aún"), "aviso inesperado: {texto}");
    assert!(estado.tomar_steam().is_empty());
}

#[test]
fn invitado_se_une_y_ambos_lados_ven_el_mismo_roster() {
    let (red, host, guest) = red_con_invitado("2468");
    let h = &red.nodos[host].estado;
    let g = &red.nodos[guest].estado;

    assert_eq!(g.fase, Fase::EnSala, "el invitado debe quedar dentro");
    assert_eq!(g.rol, Some(Rol::Invitado));
    assert_eq!(g.mi_id, 2, "primer id de invitado");
    assert_eq!(g.host_id, 1);
    assert_eq!(g.mi_steam_id, Some(GUEST));
    assert_eq!(criteria_nombres(h), vec!["Ana", "Beto"]);
    assert_eq!(criteria_nombres(g), vec!["Ana", "Beto"]);

    let id_guest = mi_id(&red, guest);
    let hp = h.participantes.get(&id_guest).expect("invitado en el host");
    assert_eq!(hp.steam_id, GUEST);
    assert!(!hp.es_anfitrion);
    let gp = g.participantes.get(&g.mi_id).expect("invitado en sí mismo");
    assert!(!gp.es_anfitrion);
    assert!(g.participantes.get(&1).expect("anfitrión").es_anfitrion);
    // El anfitrión reenvía el audio que le llegue; el invitado sólo habla con él.
    assert_eq!(g.host_steam_id, Some(HOST));
    assert_eq!(h.host_steam_id, Some(HOST));
}

fn criteria_nombres(estado: &EstadoSala) -> Vec<&str> {
    let mut nombres: Vec<&str> = estado
        .participantes
        .values()
        .map(|p| p.nombre.as_str())
        .collect();
    nombres.sort_unstable();
    nombres
}

#[test]
fn el_pin_se_comprueba_en_el_anfitrion() {
    let (mut red, host) = red_con_anfitrion("1234");
    let guest = red.agregar(GUEST);
    unirse_como(&mut red, guest, host, "Beto", "9999", false);

    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(guest), "PIN incorrecto.");
    assert_eq!(red.nodos[host].estado.participantes.len(), 1);
    assert!(!participa(&red, host, GUEST));
    // Se registra el rechazo en el lado del anfitrión.
    assert!(red.nodos[host]
        .estado
        .registro
        .iter()
        .any(|l| l.texto.contains("PIN incorrecto")));
}

#[test]
fn el_codigo_vacio_o_ajeno_no_inicia_ninguna_conexion() {
    let mut red = RedFalsa::default();
    let guest = red.agregar(GUEST);
    red.mandar(
        guest,
        CoreCmd::UnirseSala {
            nombre: "Beto".into(),
            codigo: "no es un código".into(),
            pin: String::new(),
            forzar_relay: false,
        },
    );
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert!(red.nodos[guest]
        .estado
        .aviso
        .as_ref()
        .is_some_and(|a| a.texto.contains("VZ-")));
    assert!(red.nodos[guest].estado.steam_cmd.is_empty());
}

#[test]
fn sala_llena_rechaza_al_invitado_numero_17() {
    let (mut red, host) = red_con_anfitrion("");
    for i in 0..15u64 {
        let guest = red.agregar(id_anon(1000 + i));
        unirse_como(&mut red, guest, host, &format!("Invitado {i}"), "", false);
        assert_eq!(
            red.nodos[guest].estado.fase,
            Fase::EnSala,
            "invitado {i} debería entrar"
        );
    }
    assert_eq!(red.nodos[host].estado.participantes.len(), 16);

    let lleno = red.agregar(id_anon(2000));
    unirse_como(&mut red, lleno, host, "Sobrante", "", false);

    assert_eq!(red.nodos[lleno].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(lleno), "La sala está llena.");
    assert_eq!(red.nodos[host].estado.participantes.len(), 16);
    assert!(!participa(&red, host, id_anon(2000)));
}

#[test]
fn expulsar_saca_al_invitado_y_actualiza_al_resto() {
    let (mut red, host, guest_a) = red_con_invitado("");
    let guest_b = red.agregar(id_anon(3));
    unirse_como(&mut red, guest_b, host, "Caro", "", false);
    let id_a = mi_id(&red, guest_a);
    assert!(red.nodos[host].estado.participantes.contains_key(&id_a));

    red.mandar(host, CoreCmd::Expulsar { id: id_a });

    assert_eq!(red.nodos[guest_a].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(guest_a), "Te expulsaron de la sala.");
    assert!(!red.nodos[host].estado.participantes.contains_key(&id_a));
    assert!(!participa(&red, guest_b, GUEST));
    assert_eq!(red.nodos[host].estado.participantes.len(), 2);
    assert!(red.nodos[guest_b].estado.fase == Fase::EnSala);
    // El anfitrión deja de mezclar al que ya no está.
    assert!(red.nodos[host]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::Ingest { sender, voice: false, .. } if *sender == id_a)));
}

#[test]
fn bloquear_impide_reentrar_hasta_desbloquear() {
    let (mut red, host, guest) = red_con_invitado("");
    let id_guest = mi_id(&red, guest);

    red.mandar(host, CoreCmd::Bloquear { id: id_guest });
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(guest), "Estás bloqueado en esta sala.");
    assert_eq!(red.nodos[host].estado.bloqueados.len(), 1);
    assert!(red.nodos[host].estado.bloqueados.contains(&GUEST));

    // Reintento desde el mismo proceso: el anfitrión lo desconecta al conectar.
    unirse_como(&mut red, guest, host, "Beto", "", false);
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert!(!participa(&red, host, GUEST));
    assert_eq!(red.nodos[host].estado.participantes.len(), 1);

    red.mandar(host, CoreCmd::Desbloquear { steam_id: GUEST });
    assert!(red.nodos[host].estado.bloqueados.is_empty());

    unirse_como(&mut red, guest, host, "Beto", "", false);
    assert_eq!(red.nodos[guest].estado.fase, Fase::EnSala);
    assert!(participa(&red, host, GUEST));
    assert_eq!(red.nodos[host].estado.participantes.len(), 2);
}

#[test]
fn salir_voluntariamente_emite_bye_y_libera_al_invitado() {
    let (mut red, host, guest) = red_con_invitado("");
    let id_guest = mi_id(&red, guest);

    red.mandar(guest, CoreCmd::SalirDeSala);

    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(guest), "Saliste de la sala.");
    assert!(red.nodos[host].estado.participantes.len() == 1);
    assert!(!red.nodos[host].estado.participantes.contains_key(&id_guest));
    assert!(red.nodos[host]
        .estado
        .registro
        .iter()
        .any(|l| l.texto.contains("Beto salió de la sala")));
}

#[test]
fn cerrar_la_sala_devuelve_a_todos_al_lobby() {
    let (mut red, host, guest) = red_con_invitado("");

    red.mandar(host, CoreCmd::SalirDeSala);

    assert_eq!(red.nodos[host].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(host), "Cerraste la sala.");
    assert_eq!(red.nodos[host].estado.participantes.len(), 0);

    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(guest), "El anfitrión cerró la sala.");
    assert_eq!(red.nodos[guest].estado.participantes.len(), 0);
}

#[test]
fn silenciar_y_ensordecer_se_sincronizan_por_el_roster() {
    let (mut red, host, guest) = red_con_invitado("");
    let id_guest = mi_id(&red, guest);

    red.mandar(guest, CoreCmd::CambiarSilencio(true));
    {
        let hp = red.nodos[host]
            .estado
            .participantes
            .get(&id_guest)
            .expect("invitado");
        assert!(hp.silenciado && !hp.ensordecido);
        let gp = red.nodos[guest]
            .estado
            .participantes
            .get(&id_guest)
            .expect("yo");
        assert!(gp.silenciado);
    }

    // Ensordecer implica silenciar; al deshacerlo se recupera el estado previo.
    red.mandar(guest, CoreCmd::CambiarSordera(true));
    {
        let hp = red.nodos[host]
            .estado
            .participantes
            .get(&id_guest)
            .expect("invitado");
        assert!(hp.silenciado && hp.ensordecido);
    }
    red.mandar(guest, CoreCmd::CambiarSordera(false));
    {
        let hp = red.nodos[host]
            .estado
            .participantes
            .get(&id_guest)
            .expect("invitado");
        assert!(hp.silenciado && !hp.ensordecido);
    }
    assert!(red.nodos[guest]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::SetDeafened(true))));
    assert!(red.nodos[guest]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::SetDeafened(false))));
}

#[test]
fn el_primer_invitado_recibe_el_audio_de_los_demas_sin_retorno() {
    let (mut red, host, guest_a) = red_con_invitado("");
    red.nodos[guest_a].audio.clear();
    red.nodos[host].audio.clear();
    let guest_b = red.agregar(id_anon(3));
    unirse_como(&mut red, guest_b, host, "Caro", "", false);
    let id_a = mi_id(&red, guest_a);
    let id_b = mi_id(&red, guest_b);
    red.nodos[guest_a].audio.clear();
    red.nodos[guest_b].audio.clear();
    red.nodos[host].audio.clear();

    // Audio del invitado A (aunque ponga un remitente falso, el anfitrión lo
    // reescribe con el id que él le asignó).
    let falsificado = protocol::encode(&Message::Audio {
        sender: 999,
        seq: 7,
        voice: true,
        data: vec![0xF8, 1, 2, 3],
    });
    red.pendientes.push_back((
        HOST,
        SteamEvent::Message {
            peer: GUEST,
            data: falsificado,
        },
    ));
    red.procesar_todo();

    let host_ingest = red.nodos[host]
        .audio
        .iter()
        .find_map(|c| match c {
            AudioCmd::Ingest {
                sender,
                seq,
                voice,
                data,
            } if *voice => Some((*sender, *seq, data.clone())),
            _ => None,
        })
        .expect("el anfitrión debe decodificar el audio localmente");
    assert_eq!(host_ingest.0, id_a);
    assert_eq!(host_ingest.1, 7);

    let b_ingest = red.nodos[guest_b]
        .audio
        .iter()
        .find_map(|c| match c {
            AudioCmd::Ingest {
                sender, seq, voice, ..
            } if *voice => Some((*sender, *seq)),
            _ => None,
        })
        .expect("B debe recibir el audio reenviado");
    assert_eq!(b_ingest, (id_a, 7));
    assert_eq!(id_b, 3);
    assert!(
        !red.nodos[guest_a]
            .audio
            .iter()
            .any(|c| matches!(c, AudioCmd::Ingest { voice: true, .. })),
        "el remitente no debe recibir su propio audio"
    );
}

#[test]
fn el_audio_de_un_invitado_silenciado_no_se_mezcla_ni_reenvia() {
    let (mut red, host, guest_a) = red_con_invitado("");
    let guest_b = red.agregar(id_anon(3));
    unirse_como(&mut red, guest_b, host, "Caro", "", false);
    red.mandar(guest_a, CoreCmd::CambiarSilencio(true));
    red.nodos[host].audio.clear();
    red.nodos[guest_b].audio.clear();
    red.nodos[guest_a].audio.clear();

    // A insiste en mandar voz aunque su estado dice que está silenciado.
    red.pendientes.push_back((
        HOST,
        SteamEvent::Message {
            peer: GUEST,
            data: protocol::encode(&Message::Audio {
                sender: mi_id(&red, guest_a),
                seq: 8,
                voice: true,
                data: vec![0xF8, 4, 5],
            }),
        },
    ));
    red.procesar_todo();

    assert!(!red.nodos[host]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::Ingest { voice: true, .. })));
    assert!(!red.nodos[guest_b]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::Ingest { voice: true, .. })));
}

#[test]
fn ping_pong_mide_el_rtt_en_ambos_sentidos() {
    let (mut red, host, guest) = red_con_invitado("");
    red.nodos[host].audio.clear();

    // Al entrar se fija el último ping en el pasado, así que un tick ya toca.
    let ahora = Instant::now();
    red.tick(host, ahora);
    red.tick(guest, ahora);

    let h = &red.nodos[host].estado;
    let g = &red.nodos[guest].estado;
    assert!(
        g.enlace_host.ping_ms.is_some(),
        "el invitado recibió su PONG"
    );
    let id_guest = mi_id(&red, guest);
    assert!(
        h.participantes
            .get(&id_guest)
            .is_some_and(|p| p.ping_app.is_some()),
        "el anfitrión midió el RTT de su PING"
    );
}

// ============================================================================
// Tiempos, rechazos y casos límite
// ============================================================================

#[test]
fn tiempo_agotado_al_conectar_devuelve_al_invitado_al_lobby() {
    let mut red = RedFalsa::default();
    let guest = red.agregar(GUEST);
    red.mandar(
        guest,
        CoreCmd::UnirseSala {
            nombre: "Beto".into(),
            codigo: encode_room_code(id_anon(4242)),
            pin: String::new(),
            forzar_relay: false,
        },
    );
    assert_eq!(red.nodos[guest].estado.fase, Fase::Uniendo);
    assert!(red.nodos[guest].estado.unirse_desde.is_some());

    red.tick(guest, Instant::now() + std::time::Duration::from_secs(16));

    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert!(red.aviso(guest).contains("tiempo agotado"));
}

#[test]
fn el_anfitrion_no_responde_y_se_agota_el_saludo() {
    let (mut red, host, guest) = red_con_invitado("");
    // Coloca el estado justo después de enviar el HELLO, antes del WELCOME.
    {
        let estado = &mut red.nodos[guest].estado;
        estado.fase = Fase::Uniendo;
        estado.saludo_enviado = Some(Instant::now() - std::time::Duration::from_secs(9));
        estado.unirse_desde = Some(Instant::now());
    }
    red.tick(guest, Instant::now());
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert!(red.aviso(guest).contains("no respondió"));
    // El anfitrión se entera por la desconexión.
    assert!(!participa(&red, host, GUEST));
}

#[test]
fn las_conexiones_pendientes_vencen_y_estan_limitadas() {
    let (mut red, host) = red_con_anfitrion("");
    let inicio = Instant::now();

    for i in 0..MAX_PENDIENTES as u64 {
        red.nodos[host]
            .estado
            .procesar_steam(SteamEvent::PeerConnected {
                peer: id_anon(5000 + i),
                relay: false,
                vport: 0,
            });
    }
    assert_eq!(red.nodos[host].estado.pendientes.len(), MAX_PENDIENTES);
    red.nodos[host].estado.tomar_steam();

    // Una conexión más sin HELLO se rechaza inmediatamente.
    let sobrante = id_anon(5999);
    red.nodos[host]
        .estado
        .procesar_steam(SteamEvent::PeerConnected {
            peer: sobrante,
            relay: false,
            vport: 0,
        });
    let efectos = red.nodos[host].estado.tomar_steam();
    assert!(efectos.iter().any(|c| matches!(
        c,
        SteamCmd::DisconnectPeer { peer, .. } if *peer == sobrante
    )));
    assert!(!red.nodos[host].estado.pendientes.contains_key(&sobrante));

    // Pasado el plazo, todas las mudas se desconectan.
    red.tick(
        host,
        inicio + PENDING_TIMEOUT + std::time::Duration::from_secs(1),
    );
    assert!(red.nodos[host].estado.pendientes.is_empty());
}

#[test]
fn una_version_incompatible_se_rechaza_y_desconecta() {
    let (mut red, host) = red_con_anfitrion("");
    let intruso = id_anon(777);
    red.nodos[host].estado.tomar_steam();
    red.nodos[host]
        .estado
        .procesar_steam(SteamEvent::PeerConnected {
            peer: intruso,
            relay: false,
            vport: 0,
        });
    red.nodos[host].estado.procesar_steam(SteamEvent::Message {
        peer: intruso,
        data: b"VZ\x09\x07".to_vec(),
    });
    let efectos = red.nodos[host].estado.tomar_steam();
    assert!(efectos.iter().any(|c| matches!(
        c,
        SteamCmd::Send { peer, reliable: true, .. } if *peer == intruso
    )));
    assert!(efectos.iter().any(|c| matches!(
        c,
        SteamCmd::DisconnectPeer { peer, .. } if *peer == intruso
    )));
    assert!(red.nodos[host]
        .estado
        .registro
        .iter()
        .any(|l| l.texto.contains("Protocolo incompatible")));
}

#[test]
fn un_paquete_corrupto_se_registra_pero_no_tumba_la_sala() {
    let (mut red, _host, _guest) = red_con_invitado("");
    red.recoger(_guest);
    let antes = red.nodos[_guest].estado.registro.len();
    red.nodos[_guest]
        .estado
        .procesar_steam(SteamEvent::Message {
            peer: HOST,
            data: b"VZ\x01\x7f".to_vec(),
        });
    let despues = &red.nodos[_guest].estado.registro;
    assert!(despues.len() > antes);
    assert!(despues.iter().any(|l| l.texto.contains("Paquete inválido")));
    assert_eq!(red.nodos[_guest].estado.fase, Fase::EnSala);
}

#[test]
fn apagar_avisa_a_la_sala_y_envia_los_shutdown() {
    let (mut red, host, guest) = red_con_invitado("");
    red.nodos[host].audio.clear();
    red.mandar(host, CoreCmd::Apagar);

    assert!(red.nodos[host].estado.apagar());
    assert!(red.apagados.contains(&HOST));
    assert!(red.nodos[host]
        .audio
        .iter()
        .any(|c| matches!(c, AudioCmd::Shutdown)));
    // El invitado recibió ROOM_CLOSED antes de que se cerraran las conexiones.
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
}

#[test]
fn reconectar_al_mismo_peer_libera_su_id_anterior() {
    let (mut red, host, guest) = red_con_invitado("");
    let id_viejo = mi_id(&red, guest);
    red.nodos[guest]
        .estado
        .procesar_steam(SteamEvent::PeerDisconnected {
            peer: HOST,
            reason: steam::REASON_LEFT,
        });
    red.nodos[host]
        .estado
        .procesar_steam(SteamEvent::PeerDisconnected {
            peer: GUEST,
            reason: steam::REASON_LEFT,
        });
    red.recoger(host);
    red.procesar_todo();
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert_eq!(red.nodos[host].estado.participantes.len(), 1);

    unirse_como(&mut red, guest, host, "Beto", "", false);
    assert_eq!(red.nodos[guest].estado.fase, Fase::EnSala);
    let id_nuevo = mi_id(&red, guest);
    assert_ne!(id_nuevo, id_viejo, "se asigna un id nuevo al reconectar");
    assert!(red.nodos[host].estado.participantes.contains_key(&id_nuevo));
}

#[test]
fn roster_sin_mi_id_expulsa_al_invitado_de_la_sala() {
    let (mut red, _host, guest) = red_con_invitado("");
    let roster = protocol::encode(&Message::Roster {
        participants: vec![RosterEntry {
            id: 1,
            is_host: true,
            muted: false,
            deafened: false,
            name: "Ana".to_string(),
        }],
    });
    red.pendientes.push_back((
        GUEST,
        SteamEvent::Message {
            peer: HOST,
            data: roster,
        },
    ));
    red.procesar_todo();
    assert_eq!(red.nodos[guest].estado.fase, Fase::Lobby);
    assert_eq!(red.aviso(guest), "Ya no estás en la sala.");
}

#[test]
fn limpiar_y_descartar_aviso_afectan_solo_a_la_vista_del_nucleo() {
    let (mut red, host) = red_con_anfitrion("");
    assert!(red.nodos[host].estado.aviso.is_some());
    red.mandar(host, CoreCmd::DescartarAviso);
    assert!(red.nodos[host].estado.aviso.is_none());

    red.nodos[host].estado.registrar(Nivel::Info, "una línea");
    assert!(!red.nodos[host].estado.registro.is_empty());
    red.mandar(host, CoreCmd::LimpiarRegistro);
    assert!(red.nodos[host].estado.registro.is_empty());
}

#[test]
fn aviso_caduca_con_el_reloj_inyectado() {
    let (mut red, host) = red_con_anfitrion("");
    assert!(red.nodos[host].estado.aviso.is_some());
    let vencido = red.nodos[host]
        .estado
        .aviso_hasta
        .expect("aviso con caducidad");
    red.tick(host, vencido + std::time::Duration::from_millis(1));
    assert!(red.nodos[host].estado.aviso.is_none());
}

#[test]
fn estado_apagado_no_emite_pings() {
    let (mut red, host, guest) = red_con_invitado("");
    red.mandar(host, CoreCmd::Apagar);
    red.nodos[host].estado.steam_cmd.clear();
    red.tick(host, Instant::now() + PING_INTERVAL * 3);
    assert!(red.nodos[host].estado.steam_cmd.is_empty());
    let _ = guest;
}
