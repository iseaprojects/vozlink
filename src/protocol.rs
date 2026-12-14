//! Protocolo de aplicación de VozLink.
//!
//! Todos los mensajes viajan dentro de conexiones de Steam (`ISteamNetworkingSockets`),
//! que ya cifran y autentican el transporte. El formato es binario y pequeño:
//!
//! ```text
//! [ 'V' 'Z' ][ versión: u8 ][ tipo: u8 ][ carga… ]
//! ```
//!
//! La sala es en estrella: el anfitrión recibe el audio de cada invitado, lo
//! mezcla en su propio equipo y lo reenvía al resto. Los mensajes de control
//! (`HELLO`, `WELCOME`, `ROSTER`, `REJECT`, `STATE`, `BYE`, `ROOM_CLOSED`) van
//! por el canal fiable; el audio (`AUDIO`) va por el canal no fiable para que
//! un paquete perdido no bloquee los siguientes.

use std::fmt;

pub const MAGIC: [u8; 2] = *b"VZ";
pub const PROTOCOL_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 4;

pub const MAX_NAME_BYTES: usize = 48;
pub const MAX_ROOM_NAME_BYTES: usize = 80;
pub const MAX_PIN_BYTES: usize = 32;
pub const MAX_REASON_BYTES: usize = 160;
/// Tamaño máximo de un paquete Opus (1275 bytes según RFC 6716).
pub const MAX_AUDIO_BYTES: usize = 1275;
/// Aforo máximo de la sala, contando al anfitrión.
pub const MAX_PARTICIPANTS: usize = 16;
/// El aforo en el protocolo se codifica en un `u8`.
const _: () = assert!(MAX_PARTICIPANTS <= u8::MAX as usize);

pub const AUDIO_FLAG_VOICE: u8 = 0x01;
pub const STATE_FLAG_MUTED: u8 = 0x01;
pub const STATE_FLAG_DEAFENED: u8 = 0x02;
pub const ROSTER_FLAG_HOST: u8 = 0x01;
pub const ROSTER_FLAG_MUTED: u8 = 0x02;
pub const ROSTER_FLAG_DEAFENED: u8 = 0x04;

const T_HELLO: u8 = 0x01;
const T_WELCOME: u8 = 0x02;
const T_REJECT: u8 = 0x03;
const T_ROSTER: u8 = 0x04;
const T_AUDIO: u8 = 0x05;
const T_STATE: u8 = 0x06;
const T_BYE: u8 = 0x07;
const T_ROOM_CLOSED: u8 = 0x08;
const T_PING: u8 = 0x09;
const T_PONG: u8 = 0x0A;

/// Motivo de rechazo de entrada a una sala.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectCode {
    Generic = 0,
    BadVersion = 1,
    BadPin = 2,
    Full = 3,
    Kicked = 4,
    Blocked = 5,
    RoomClosed = 6,
    BadName = 7,
}

impl RejectCode {
    pub fn from_u8(valor: u8) -> Option<Self> {
        Some(match valor {
            0 => Self::Generic,
            1 => Self::BadVersion,
            2 => Self::BadPin,
            3 => Self::Full,
            4 => Self::Kicked,
            5 => Self::Blocked,
            6 => Self::RoomClosed,
            7 => Self::BadName,
            _ => return None,
        })
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// Entrada de la lista de participantes que reparte el anfitrión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterEntry {
    pub id: u32,
    pub is_host: bool,
    pub muted: bool,
    pub deafened: bool,
    pub name: String,
}

/// Mensajes de aplicación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Invitado → anfitrión: primera toma de contacto.
    Hello { name: String, pin: String },
    /// Anfitrión → invitado: entrada aceptada y número asignado.
    Welcome {
        your_id: u32,
        host_id: u32,
        room_name: String,
    },
    /// Anfitrión → invitado: entrada denegada o expulsión.
    Reject { code: RejectCode, reason: String },
    /// Anfitrión → todos: lista completa de participantes.
    Roster { participants: Vec<RosterEntry> },
    /// Audio Opus de un participante (20 ms, 48 kHz, mono).
    Audio {
        sender: u32,
        seq: u32,
        voice: bool,
        data: Vec<u8>,
    },
    /// Participante → anfitrión: cambios de micrófono/auriculares.
    State { muted: bool, deafened: bool },
    /// Invitado → anfitrión: se marcha voluntariamente.
    Bye,
    /// Anfitrión → todos: la sala se cierra.
    RoomClosed,
    /// Latido de aplicación (reloj monotónico del emisor).
    Ping { nonce: u64 },
    /// Respuesta con el mismo `nonce`.
    Pong { nonce: u64 },
}

/// Error al decodificar un datagrama de aplicación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// No empieza por la magia de VozLink (p. ej. una sonda interna de Steam).
    NotVozLink,
    /// La magia coincide pero la versión no es la nuestra.
    UnsupportedVersion(u8),
    /// Cabecera o cuerpo incompletos.
    Short,
    /// Tipo de mensaje desconocido.
    UnknownType(u8),
    /// Campos fuera de rango, texto inválido o bytes sobrantes.
    Malformed(&'static str),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotVozLink => write!(f, "el paquete no es de VozLink"),
            Self::UnsupportedVersion(v) => write!(f, "versión de protocolo no compatible ({v})"),
            Self::Short => write!(f, "el paquete está incompleto"),
            Self::UnknownType(t) => write!(f, "tipo de mensaje desconocido ({t})"),
            Self::Malformed(m) => write!(f, "paquete mal formado: {m}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Serializa un mensaje con la cabecera de protocolo.
pub fn encode(msg: &Message) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&MAGIC);
    out.push(PROTOCOL_VERSION);
    let tipo = match msg {
        Message::Hello { .. } => T_HELLO,
        Message::Welcome { .. } => T_WELCOME,
        Message::Reject { .. } => T_REJECT,
        Message::Roster { .. } => T_ROSTER,
        Message::Audio { .. } => T_AUDIO,
        Message::State { .. } => T_STATE,
        Message::Bye => T_BYE,
        Message::RoomClosed => T_ROOM_CLOSED,
        Message::Ping { .. } => T_PING,
        Message::Pong { .. } => T_PONG,
    };
    out.push(tipo);

    match msg {
        Message::Hello { name, pin } => {
            escribir_texto_u8(&mut out, name);
            escribir_texto_u8(&mut out, pin);
        }
        Message::Welcome {
            your_id,
            host_id,
            room_name,
        } => {
            out.extend_from_slice(&your_id.to_le_bytes());
            out.extend_from_slice(&host_id.to_le_bytes());
            escribir_texto_u16(&mut out, room_name);
        }
        Message::Reject { code, reason } => {
            out.push(code.as_u8());
            escribir_texto_u16(&mut out, reason);
        }
        Message::Roster { participants } => {
            out.push(participants.len() as u8);
            for p in participants {
                out.extend_from_slice(&p.id.to_le_bytes());
                let mut flags = 0u8;
                if p.is_host {
                    flags |= ROSTER_FLAG_HOST;
                }
                if p.muted {
                    flags |= ROSTER_FLAG_MUTED;
                }
                if p.deafened {
                    flags |= ROSTER_FLAG_DEAFENED;
                }
                out.push(flags);
                escribir_texto_u8(&mut out, &p.name);
            }
        }
        Message::Audio {
            sender,
            seq,
            voice,
            data,
        } => {
            out.extend_from_slice(&sender.to_le_bytes());
            out.extend_from_slice(&seq.to_le_bytes());
            out.push(if *voice { AUDIO_FLAG_VOICE } else { 0 });
            out.extend_from_slice(data);
        }
        Message::State { muted, deafened } => {
            let mut flags = 0u8;
            if *muted {
                flags |= STATE_FLAG_MUTED;
            }
            if *deafened {
                flags |= STATE_FLAG_DEAFENED;
            }
            out.push(flags);
        }
        Message::Bye | Message::RoomClosed => {}
        Message::Ping { nonce } | Message::Pong { nonce } => {
            out.extend_from_slice(&nonce.to_le_bytes());
        }
    }

    out
}

/// Decodifica un datagrama de aplicación.
pub fn decode(data: &[u8]) -> Result<Message, DecodeError> {
    if data.len() < 2 || data[0..2] != MAGIC {
        return Err(DecodeError::NotVozLink);
    }
    if data.len() < HEADER_LEN {
        return Err(DecodeError::Short);
    }
    if data[2] != PROTOCOL_VERSION {
        return Err(DecodeError::UnsupportedVersion(data[2]));
    }
    let tipo = data[3];
    let mut r = Lector::new(&data[HEADER_LEN..]);

    let msg = match tipo {
        T_HELLO => {
            let name = r.texto_u8(MAX_NAME_BYTES)?;
            let pin = r.texto_u8(MAX_PIN_BYTES)?;
            validar_nombre(&name)?;
            Message::Hello { name, pin }
        }
        T_WELCOME => {
            let your_id = r.u32()?;
            let host_id = r.u32()?;
            let room_name = r.texto_u16(MAX_ROOM_NAME_BYTES)?;
            if your_id == 0 || host_id == 0 || your_id == host_id {
                return Err(DecodeError::Malformed("identificadores de WELCOME"));
            }
            validar_texto_visible(&room_name, "nombre de sala")?;
            Message::Welcome {
                your_id,
                host_id,
                room_name,
            }
        }
        T_REJECT => {
            let code = r.u8()?;
            let code =
                RejectCode::from_u8(code).ok_or(DecodeError::Malformed("motivo de rechazo"))?;
            let reason = r.texto_u16(MAX_REASON_BYTES)?;
            validar_texto_visible(&reason, "motivo")?;
            Message::Reject { code, reason }
        }
        T_ROSTER => {
            let cuenta = r.u8()? as usize;
            if cuenta == 0 || cuenta > MAX_PARTICIPANTS {
                return Err(DecodeError::Malformed("número de participantes"));
            }
            let mut participants = Vec::with_capacity(cuenta);
            for _ in 0..cuenta {
                let id = r.u32()?;
                let flags = r.u8()?;
                let name = r.texto_u8(MAX_NAME_BYTES)?;
                if id == 0 {
                    return Err(DecodeError::Malformed("participante sin identificador"));
                }
                validar_nombre(&name)?;
                if flags & !(ROSTER_FLAG_HOST | ROSTER_FLAG_MUTED | ROSTER_FLAG_DEAFENED) != 0 {
                    return Err(DecodeError::Malformed("banderas de participante"));
                }
                if participants.iter().any(|p: &RosterEntry| p.id == id) {
                    return Err(DecodeError::Malformed("identificador duplicado"));
                }
                participants.push(RosterEntry {
                    id,
                    is_host: flags & ROSTER_FLAG_HOST != 0,
                    muted: flags & ROSTER_FLAG_MUTED != 0,
                    deafened: flags & ROSTER_FLAG_DEAFENED != 0,
                    name,
                });
            }
            if !participants.iter().any(|p| p.is_host) {
                return Err(DecodeError::Malformed("la lista no tiene anfitrión"));
            }
            Message::Roster { participants }
        }
        T_AUDIO => {
            let sender = r.u32()?;
            let seq = r.u32()?;
            let flags = r.u8()?;
            if flags & !AUDIO_FLAG_VOICE != 0 {
                return Err(DecodeError::Malformed("banderas de audio"));
            }
            let resto = r.resto();
            if resto.len() > MAX_AUDIO_BYTES {
                return Err(DecodeError::Malformed(
                    "fotograma de audio demasiado grande",
                ));
            }
            Message::Audio {
                sender,
                seq,
                voice: flags & AUDIO_FLAG_VOICE != 0,
                data: resto.to_vec(),
            }
        }
        T_STATE => {
            let flags = r.u8()?;
            if flags & !(STATE_FLAG_MUTED | STATE_FLAG_DEAFENED) != 0 {
                return Err(DecodeError::Malformed("banderas de estado"));
            }
            Message::State {
                muted: flags & STATE_FLAG_MUTED != 0,
                deafened: flags & STATE_FLAG_DEAFENED != 0,
            }
        }
        T_BYE => Message::Bye,
        T_ROOM_CLOSED => Message::RoomClosed,
        T_PING => Message::Ping { nonce: r.u64()? },
        T_PONG => Message::Pong { nonce: r.u64()? },
        otro => return Err(DecodeError::UnknownType(otro)),
    };

    if tipo != T_AUDIO && !r.esta_vacio() {
        return Err(DecodeError::Malformed("bytes sobrantes"));
    }
    Ok(msg)
}

fn escribir_texto_u8(out: &mut Vec<u8>, texto: &str) {
    out.push(texto.len().min(u8::MAX as usize) as u8);
    out.extend_from_slice(texto.as_bytes());
}

fn escribir_texto_u16(out: &mut Vec<u8>, texto: &str) {
    out.extend_from_slice(&(texto.len() as u16).to_le_bytes());
    out.extend_from_slice(texto.as_bytes());
}

fn validar_texto_visible(texto: &str, campo: &'static str) -> Result<(), DecodeError> {
    if texto.is_empty() || texto.chars().any(|c| c.is_control()) {
        return Err(DecodeError::Malformed(campo));
    }
    Ok(())
}

fn validar_nombre(texto: &str) -> Result<(), DecodeError> {
    if texto.len() > MAX_NAME_BYTES {
        return Err(DecodeError::Malformed("nombre demasiado largo"));
    }
    validar_texto_visible(texto, "nombre")
}

struct Lector<'a> {
    datos: &'a [u8],
    pos: usize,
}

impl<'a> Lector<'a> {
    fn new(datos: &'a [u8]) -> Self {
        Self { datos, pos: 0 }
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        let b = *self.datos.get(self.pos).ok_or(DecodeError::Short)?;
        self.pos += 1;
        Ok(b)
    }

    fn u16(&mut self) -> Result<u16, DecodeError> {
        let bytes = self.tomar(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        let b = self.tomar(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self) -> Result<u64, DecodeError> {
        let b = self.tomar(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn tomar(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let fin = self.pos.checked_add(n).ok_or(DecodeError::Short)?;
        let trozo = self.datos.get(self.pos..fin).ok_or(DecodeError::Short)?;
        self.pos = fin;
        Ok(trozo)
    }

    fn texto_u8(&mut self, max: usize) -> Result<String, DecodeError> {
        let n = self.u8()? as usize;
        if n > max {
            return Err(DecodeError::Malformed("texto demasiado largo"));
        }
        let bytes = self.tomar(n)?;
        let texto =
            std::str::from_utf8(bytes).map_err(|_| DecodeError::Malformed("UTF-8 inválido"))?;
        Ok(texto.to_string())
    }

    fn texto_u16(&mut self, max: usize) -> Result<String, DecodeError> {
        let n = self.u16()? as usize;
        if n > max {
            return Err(DecodeError::Malformed("texto demasiado largo"));
        }
        let bytes = self.tomar(n)?;
        let texto =
            std::str::from_utf8(bytes).map_err(|_| DecodeError::Malformed("UTF-8 inválido"))?;
        Ok(texto.to_string())
    }

    fn resto(&mut self) -> &'a [u8] {
        let r = &self.datos[self.pos..];
        self.pos = self.datos.len();
        r
    }

    fn esta_vacio(&self) -> bool {
        self.pos == self.datos.len()
    }
}

/// Limpia un nombre escrito por el usuario: sin caracteres de control, sin
/// espacios sobrantes y recortado a `max_chars` caracteres.
pub fn limpiar_texto(texto: &str, max_chars: usize, por_defecto: &str) -> String {
    let limpio: String = texto
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if limpio.is_empty() {
        return por_defecto.to_string();
    }
    limpio
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Recorta un texto a `max_chars` sin dejar espacios al final.
pub fn recortar(texto: &str, max_chars: usize) -> String {
    texto
        .chars()
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vuelta(msg: Message) {
        let bytes = encode(&msg);
        assert_eq!(&bytes[0..2], b"VZ");
        assert_eq!(bytes[2], PROTOCOL_VERSION);
        match decode(&bytes) {
            Ok(otro) => assert_eq!(otro, msg),
            Err(e) => panic!("no se pudo decodificar {msg:?}: {e}"),
        }
    }

    #[test]
    fn todos_los_mensajes_van_y_vuelven() {
        vuelta(Message::Hello {
            name: "Ana".into(),
            pin: "1234".into(),
        });
        vuelta(Message::Welcome {
            your_id: 2,
            host_id: 1,
            room_name: "Noche de partida".into(),
        });
        vuelta(Message::Reject {
            code: RejectCode::BadPin,
            reason: "PIN incorrecto".into(),
        });
        vuelta(Message::Roster {
            participants: vec![
                RosterEntry {
                    id: 1,
                    is_host: true,
                    muted: false,
                    deafened: false,
                    name: "Anfitrión".into(),
                },
                RosterEntry {
                    id: 2,
                    is_host: false,
                    muted: true,
                    deafened: true,
                    name: "Invitado".into(),
                },
            ],
        });
        vuelta(Message::Audio {
            sender: 7,
            seq: 4294967290,
            voice: true,
            data: vec![0xF8, 0xFF, 0xFE, 1, 2, 3],
        });
        vuelta(Message::Audio {
            sender: 2,
            seq: 1,
            voice: false,
            data: vec![],
        });
        vuelta(Message::State {
            muted: true,
            deafened: false,
        });
        vuelta(Message::State {
            muted: true,
            deafened: true,
        });
        vuelta(Message::Bye);
        vuelta(Message::RoomClosed);
        vuelta(Message::Ping {
            nonce: 0xDEAD_BEEF_CAFE_BABE,
        });
        vuelta(Message::Pong {
            nonce: 0xDEAD_BEEF_CAFE_BABE,
        });
    }

    #[test]
    fn acepta_acentos_y_emoji_en_los_nombres() {
        vuelta(Message::Hello {
            name: "José 🎧".into(),
            pin: String::new(),
        });
        vuelta(Message::Welcome {
            your_id: 5,
            host_id: 1,
            room_name: "Charla de años 🚀".into(),
        });
    }

    #[test]
    fn rechaza_basura_y_paquetes_truncados() {
        assert_eq!(decode(b""), Err(DecodeError::NotVozLink));
        assert_eq!(decode(b"hola que tal"), Err(DecodeError::NotVozLink));
        assert_eq!(decode(b"VZ"), Err(DecodeError::Short));
        assert_eq!(
            decode(b"VZ\x02\x07"),
            Err(DecodeError::UnsupportedVersion(2))
        );
        assert_eq!(decode(b"VZ\x01\x7f"), Err(DecodeError::UnknownType(0x7f)));

        let valido = encode(&Message::Hello {
            name: "Ana".into(),
            pin: "1".into(),
        });
        for corte in 3..valido.len() {
            assert!(
                matches!(
                    decode(&valido[..corte]),
                    Err(DecodeError::Short) | Err(DecodeError::Malformed(_))
                ),
                "el corte {corte} debería fallar"
            );
        }
    }

    #[test]
    fn rechaza_campos_fuera_de_rango() {
        // ROSTER vacío.
        let mut r = Vec::from(*b"VZ\x01\x04");
        r.push(0);
        assert!(matches!(decode(&r), Err(DecodeError::Malformed(_))));

        // ROSTER con 17 participantes.
        let mut r = Vec::from(*b"VZ\x01\x04");
        r.push(17);
        assert!(matches!(decode(&r), Err(DecodeError::Malformed(_))));

        // AUDIO con banderas desconocidas.
        let mut a = Vec::from(*b"VZ\x01\x05");
        a.extend_from_slice(&2u32.to_le_bytes());
        a.extend_from_slice(&0u32.to_le_bytes());
        a.push(0x80);
        a.push(0);
        assert!(matches!(decode(&a), Err(DecodeError::Malformed(_))));

        // Bytes de más en un mensaje de longitud fija.
        let mut p = encode(&Message::Bye);
        p.push(0);
        assert_eq!(decode(&p), Err(DecodeError::Malformed("bytes sobrantes")));

        // Nombre con caracteres de control.
        let mut h = Vec::from(*b"VZ\x01\x01");
        h.push(3);
        h.extend_from_slice(b"A\x00B");
        h.push(0);
        assert!(matches!(decode(&h), Err(DecodeError::Malformed(_))));
    }

    #[test]
    fn el_audio_demasiado_grande_se_rechaza() {
        let grande = vec![0u8; MAX_AUDIO_BYTES + 1];
        let msg = Message::Audio {
            sender: 1,
            seq: 1,
            voice: true,
            data: grande,
        };
        assert!(matches!(
            decode(&encode(&msg)),
            Err(DecodeError::Malformed(_))
        ));
    }

    #[test]
    fn limpiar_texto_recorta_y_quita_controles() {
        assert_eq!(
            limpiar_texto("  Juan   Pérez \n", 24, "Invitado"),
            "Juan Pérez"
        );
        assert_eq!(limpiar_texto("   \t ", 24, "Invitado"), "Invitado");
        assert_eq!(limpiar_texto("abcdefgh", 4, "Invitado"), "abcd");
        assert_eq!(limpiar_texto("a\u{0007}b", 24, "Invitado"), "ab");
    }
}
