//! Audio de VozLink: captura, Opus, reproducción y mezcla.
//!
//! # Piezas e hilos
//!
//! * **Hilo de control** (`audio_thread`): es el único dueño de los `cpal::Stream`.
//!   Abre/cierra micrófono y altavoz cuando llegan órdenes por `AudioCmd` y
//!   decodifica el Opus recibido y entrega las tramas PCM al callback de salida
//!   por un anillo SPSC. Los streams de `cpal` no se pueden mover entre hilos,
//!   por eso viven aquí y no en el hilo de Steam ni en el del núcleo.
//! * **Hilo de captura** (`hilo_captura`): vacía el anillo de muestras que
//!   escribe el callback del micrófono, las lleva a 48 kHz, aplica ganancia y
//!   puerta de ruido, codifica en Opus cada 20 ms y entrega `AudioEvent::Frame`
//!   al núcleo para que lo envíe por Steam.
//! * **Callback de captura**: convierte a mono y empuja muestras `f32` a un
//!   anillo SPSC preasignado; no reserva memoria por bloque.
//! * **Callback de salida** (`PlaybackEngine`): es el único dueño del `Mixer`.
//!   Recibe órdenes por otro anillo SPSC, mezcla las tramas decodificadas de
//!   cada participante con su volumen y el general, limita suavemente y
//!   convierte al formato del dispositivo. Para un dispositivo a 44.1 kHz o
//!   96 kHz hay un remuestreador lineal con estado; a 48 kHz no se toca nada.
//!
//! El mezclador usa un número fijo de ranuras con buffers PCM preasignados
//! (`MAX_PARTICIPANTS`), de modo que el callback ni bloquea ni asigna memoria
//! en el camino normal. Los descartes del jitter buffer se publican con un
//! atómico y quién está hablando se sigue en el hilo de control.
//!
//! # Formato de voz
//!
//! 48 kHz, mono, tramas de 20 ms (960 muestras), Opus a 32 kbps de media con
//! VBR, complejidad 5, aplicación VoIP y FEC en banda al 10 % de pérdida
//! supuesta. El jitter buffer de cada remitente guarda hasta 10 tramas
//! (200 ms) y espera a tener 2 (40 ms) antes de empezar a reproducir.

use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use opus1::{Application, Bitrate, Channels, InbandFec, OpusDecoder, OpusEncoder, SampleRate};
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::protocol::MAX_PARTICIPANTS;

/// Frecuencia de trabajo de la voz.
pub const SAMPLE_RATE: u32 = 48_000;
/// Muestras de una trama de 20 ms a 48 kHz.
pub const FRAME_SAMPLES: usize = 960;
/// Duración de una trama en milisegundos.
pub const FRAME_MS: u32 = 20;
/// Caudal objetivo de Opus en bits por segundo.
pub const OPUS_BITRATE: u32 = 32_000;
/// Tamaño máximo de un paquete Opus (RFC 6716).
const OPUS_MAX_BYTES: usize = 1275;
/// Tramas en el jitter buffer antes de descartar la más vieja.
const MAX_BUFFER_FRAMES: usize = 10;
/// Tramas que se esperan al arrancar una racha de voz (40 ms).
const PREBUFFER_FRAMES: usize = 2;
/// Tiempo máximo esperando ese prebuffer si el emisor va justo de ritmo.
const PREBUFFER_WAIT: Duration = Duration::from_millis(80);
/// Huecos de secuencia (en tramas) que se rellenan con FEC/PLC. Un hueco
/// mayor se acepta como salto sin intentar ocultar tanto silencio.
const MAX_HUECO_OCULTABLE: u32 = 3;
/// Un salto de secuencia mayor que esto sólo puede ser un paquete atrasado o
/// una resincronización tras un parón largo.
const MAX_SALTO_NORMAL: u32 = 250;
/// Si la última trama aceptada llegó hace menos que esto, un salto enorme es
/// un paquete atrasado: se descarta para no romper la detección de huecos.
const VENTANA_REORDEN: Duration = Duration::from_millis(1000);
/// Tiempo que la puerta sigue abierta tras detectar voz.
const HANGOVER: Duration = Duration::from_millis(280);
/// Cada cuántas tramas (20 ms) se manda un aviso de silencio al estar callado.
const KEEPALIVE_EVERY: u32 = 25;
/// Un participante cuenta como «hablando» si su última trama de voz es más
/// reciente que esto.
const SPEAKING_HOLD: Duration = Duration::from_millis(300);
/// Muestras mono que caben en el anillo de captura (~1 s a 48 kHz).
const CAPTURE_RING: usize = 48_000;
/// Órdenes que caben en el anillo hacia el callback de salida. Cada trama PCM
/// ocupa ~3,9 KiB, así que 256 entradas son ~1 MiB de memoria fija.
const RENDER_QUEUE: usize = 256;

pub const MIC_GAIN_MIN_DB: f32 = -12.0;
pub const MIC_GAIN_MAX_DB: f32 = 18.0;
pub const GATE_DB_MIN: f32 = -54.0;
pub const GATE_DB_MAX: f32 = -16.0;
/// Umbral de puerta por defecto, en RMS lineal (~-36.5 dBFS).
pub const DEFAULT_GATE_RMS: f32 = 0.015;
/// Volumen máximo permitido (150 %).
pub const VOLUME_MAX: f32 = 1.5;

/// Bloquea un mutex aunque otro hilo haya entrado en pánico con él: el estado
/// de audio es recuperable y no queremos tumbar el hilo de Steam por eso.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// ============================================================================
// Estado compartido con la interfaz
// ============================================================================

/// Instantánea del estado de audio que la interfaz lee en cada repintado.
#[derive(Clone)]
pub struct AudioShared {
    pub input_devices: Vec<String>,
    pub output_devices: Vec<String>,
    pub input_default: Option<String>,
    pub output_default: Option<String>,
    /// Dispositivo pedido por el usuario; `None` = el predeterminado.
    pub input_selected: Option<String>,
    pub output_selected: Option<String>,
    /// Dispositivo realmente abierto.
    pub input_active: Option<String>,
    pub output_active: Option<String>,
    pub input_format: Option<String>,
    pub output_format: Option<String>,
    pub input_error: Option<String>,
    pub output_error: Option<String>,
    /// Nivel de entrada suavizado, de 0 a 1.
    pub mic_level: f32,
    /// La puerta de voz está abierta (y el micro no está silenciado).
    pub gate_open: bool,
    pub muted: bool,
    pub deafened: bool,
    pub in_room: bool,
    /// Ganancia lineal del micrófono (1.0 = 0 dB).
    pub mic_gain: f32,
    /// Umbral de la puerta en RMS lineal.
    pub gate_threshold: f32,
    pub master_volume: f32,
    pub peer_volumes: HashMap<u32, f32>,
    pub tx_voice_frames: u64,
    pub tx_bytes: u64,
    pub encode_errors: u64,
    /// Bloques descartados por el callback de captura (se lee con `load`).
    pub input_drops: Arc<AtomicU64>,
    pub rx_voice_frames: u64,
    pub plc_frames: u64,
    pub decode_errors: u64,
}

impl AudioShared {
    pub(crate) fn inicial() -> Self {
        let input_drops = Arc::new(AtomicU64::new(0));
        Self {
            input_devices: Vec::new(),
            output_devices: Vec::new(),
            input_default: None,
            output_default: None,
            input_selected: None,
            output_selected: None,
            input_active: None,
            output_active: None,
            input_format: None,
            output_format: None,
            input_error: None,
            output_error: None,
            mic_level: 0.0,
            gate_open: false,
            muted: false,
            deafened: false,
            in_room: false,
            mic_gain: 1.0,
            gate_threshold: DEFAULT_GATE_RMS,
            master_volume: 1.0,
            peer_volumes: HashMap::new(),
            tx_voice_frames: 0,
            tx_bytes: 0,
            encode_errors: 0,
            input_drops,
            rx_voice_frames: 0,
            plc_frames: 0,
            decode_errors: 0,
        }
    }
}

/// Órdenes para el hilo de audio.
#[derive(Debug, Clone)]
pub enum AudioCmd {
    RefreshDevices,
    SetInputDevice(Option<String>),
    SetOutputDevice(Option<String>),
    SetMuted(bool),
    SetDeafened(bool),
    SetInRoom(bool),
    /// Ganancia lineal del micrófono.
    SetMicGain(f32),
    SetMasterVolume(f32),
    /// Umbral de la puerta en RMS lineal.
    SetGateThreshold(f32),
    SetPeerVolume {
        id: u32,
        volume: f32,
    },
    /// Participantes actuales: se descartan los flujos de quien ya no está.
    SetRoster(Vec<u32>),
    /// Paquete Opus recibido de un participante.
    Ingest {
        sender: u32,
        seq: u32,
        voice: bool,
        data: Vec<u8>,
    },
    /// Vacía decodificadores, buffers y contadores (al salir de una sala).
    ResetPlayback,
    Shutdown,
}

/// Eventos del audio al núcleo.
#[derive(Debug)]
pub enum AudioEvent {
    /// Trama lista para enviar. `voice = false` y `data` vacío es un aviso de
    /// silencio (mantiene vivo el flujo sin gastar ancho de banda).
    Frame {
        seq: u32,
        voice: bool,
        data: Vec<u8>,
    },
    Log(String),
}

/// Asa que usan el núcleo y la interfaz para hablar con el audio.
#[derive(Clone)]
pub struct AudioHandle {
    cmd_tx: Sender<AudioCmd>,
    shared: Arc<Mutex<AudioShared>>,
    /// Último instante en que llegó voz decodificada de cada participante.
    hablantes: Arc<Mutex<HashMap<u32, Instant>>>,
    /// Tomas descartadas por el jitter buffer, actualizado desde el callback
    /// de salida sin locks.
    descartes: Arc<AtomicU64>,
}

impl AudioHandle {
    /// Copia del estado de audio para la interfaz.
    pub fn shared(&self) -> AudioShared {
        lock(&self.shared).clone()
    }

    /// Envía una orden (ignora el error si el hilo ya terminó).
    pub fn send(&self, cmd: AudioCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Entrega al decodificador un paquete recibido de `sender`.
    pub fn ingest(&self, sender: u32, seq: u32, voice: bool, data: Vec<u8>) {
        self.send(AudioCmd::Ingest {
            sender,
            seq,
            voice,
            data,
        });
    }

    /// Identificadores que están hablando ahora mismo.
    pub fn active_speakers(&self) -> HashSet<u32> {
        hablantes_activos(&lock(&self.hablantes), Instant::now())
    }

    /// Tramas descartadas por desbordamiento del jitter buffer.
    pub fn buffer_drops(&self) -> u64 {
        self.descartes.load(Ordering::Relaxed)
    }
}

/// Participantes cuya última voz llegó hace menos de [`SPEAKING_HOLD`].
fn hablantes_activos(hablantes: &HashMap<u32, Instant>, ahora: Instant) -> HashSet<u32> {
    hablantes
        .iter()
        .filter(|(_, t)| ahora.duration_since(**t) < SPEAKING_HOLD)
        .map(|(id, _)| *id)
        .collect()
}

// ============================================================================
// Mezclador y jitter buffer
// ============================================================================

struct PeerMix {
    id: Option<u32>,
    frames: VecDeque<[f32; FRAME_SAMPLES]>,
    /// Momento en que el buffer pasó de vacío a tener audio.
    buffer_started: Option<Instant>,
    volume: f32,
}

impl PeerMix {
    fn nuevo() -> Self {
        Self {
            id: None,
            frames: VecDeque::with_capacity(MAX_BUFFER_FRAMES + 1),
            buffer_started: None,
            volume: 1.0,
        }
    }

    fn liberar(&mut self) {
        self.id = None;
        self.frames.clear();
        self.buffer_started = None;
        self.volume = 1.0;
    }
}

/// Mezclador de PCM 48 kHz mono propiedad del callback de salida.
///
/// Usa un número fijo de ranuras con buffers preasignados (`MAX_PARTICIPANTS`)
/// para no reservar ni liberar memoria dentro del callback de tiempo real.
pub struct Mixer {
    slots: Vec<PeerMix>,
    master_volume: f32,
    deafened: bool,
    buffer_drops: u64,
    render_buf: Vec<f32>,
    render_pos: usize,
}

impl Mixer {
    fn new() -> Self {
        Self {
            slots: (0..MAX_PARTICIPANTS).map(|_| PeerMix::nuevo()).collect(),
            master_volume: 1.0,
            deafened: false,
            buffer_drops: 0,
            render_buf: vec![0.0; FRAME_SAMPLES],
            render_pos: FRAME_SAMPLES,
        }
    }

    fn set_master(&mut self, volumen: f32) {
        self.master_volume = volumen.clamp(0.0, VOLUME_MAX);
    }

    fn set_deafened(&mut self, sordo: bool) {
        self.deafened = sordo;
    }

    fn indice(&self, id: u32) -> Option<usize> {
        self.slots.iter().position(|s| s.id == Some(id))
    }

    fn indice_libre(&self) -> Option<usize> {
        self.slots.iter().position(|s| s.id.is_none())
    }

    fn set_volume(&mut self, id: u32, volumen: f32) {
        let indice = self.indice(id).or_else(|| self.indice_libre());
        if let Some(i) = indice {
            self.slots[i].id = Some(id);
            self.slots[i].volume = volumen.clamp(0.0, VOLUME_MAX);
        }
    }

    #[cfg(test)]
    fn volume(&self, id: u32) -> f32 {
        self.indice(id).map_or(1.0, |i| self.slots[i].volume)
    }

    /// Encola una trama decodificada de 20 ms para `sender`.
    fn push_frame(&mut self, sender: u32, pcm: [f32; FRAME_SAMPLES]) {
        let indice = match self.indice(sender) {
            Some(i) => i,
            None => {
                let Some(i) = self.indice_libre() else {
                    // No quedan ranuras: no debería ocurrir con el aforo del
                    // protocolo; se descarta la trama.
                    return;
                };
                self.slots[i].id = Some(sender);
                i
            }
        };
        let ahora = Instant::now();
        while self.slots[indice].frames.len() >= MAX_BUFFER_FRAMES {
            self.slots[indice].frames.pop_front();
            self.buffer_drops += 1;
        }
        if self.slots[indice].frames.is_empty() {
            self.slots[indice].buffer_started = Some(ahora);
        }
        self.slots[indice].frames.push_back(pcm);
    }

    fn clear_streams(&mut self) {
        for slot in &mut self.slots {
            slot.liberar();
        }
        self.render_pos = FRAME_SAMPLES;
        self.render_buf.fill(0.0);
    }

    /// Conserva sólo los flujos y volúmenes de los IDs actuales.
    fn retain_ids(&mut self, ids: &[u32]) {
        for slot in &mut self.slots {
            if slot.id.is_some_and(|id| !ids.contains(&id)) {
                slot.liberar();
            }
        }
    }

    #[cfg(test)]
    fn frames_de(&self, id: u32) -> Option<usize> {
        self.indice(id).map(|i| self.slots[i].frames.len())
    }

    /// Mezcla la siguiente trama de 20 ms en `render_buf`.
    fn mix_next(&mut self) {
        let ahora = Instant::now();
        self.render_buf.fill(0.0);

        for i in 0..self.slots.len() {
            let volume = self.slots[i].volume;
            let stream = &mut self.slots[i];
            if stream.id.is_none() || stream.frames.is_empty() {
                stream.buffer_started = None;
                continue;
            }
            // Prebuffer sólo al arrancar una racha: si llegó una sola trama,
            // se espera un poco a que llegue la segunda; si el emisor va
            // justo de ritmo, se reproduce igualmente pasado el plazo.
            if stream.frames.len() < PREBUFFER_FRAMES
                && stream
                    .buffer_started
                    .is_some_and(|t| ahora.duration_since(t) < PREBUFFER_WAIT)
            {
                continue;
            }
            let Some(frame) = stream.frames.pop_front() else {
                continue;
            };
            if stream.frames.is_empty() {
                stream.buffer_started = None;
            }
            if !self.deafened && volume > 0.0 && self.master_volume > 0.0 {
                let ganancia = volume * self.master_volume;
                for (acum, muestra) in self.render_buf.iter_mut().zip(frame.iter()) {
                    *acum += *muestra * ganancia;
                }
            }
        }

        if self.deafened || self.master_volume <= 0.0 {
            self.render_buf.fill(0.0);
            return;
        }
        for muestra in &mut self.render_buf {
            *muestra = limitar_suave(*muestra);
        }
    }

    /// Llena `out` con audio mezclado a 48 kHz mono.
    fn render_mono(&mut self, mut out: &mut [f32]) {
        while !out.is_empty() {
            if self.render_pos >= FRAME_SAMPLES {
                self.mix_next();
                self.render_pos = 0;
            }
            let disponibles = FRAME_SAMPLES - self.render_pos;
            let n = out.len().min(disponibles);
            out[..n].copy_from_slice(&self.render_buf[self.render_pos..self.render_pos + n]);
            self.render_pos += n;
            let resto = out;
            out = &mut resto[n..];
        }
    }
}

/// Limitador suave: lineal para señales bajas (pendiente 1 en 0) y comprime
/// sin cortar en seco por encima de ~0.8. La salida queda en [-1, 1].
fn limitar_suave(x: f32) -> f32 {
    ((x * 0.8).tanh() / 0.8).clamp(-1.0, 1.0)
}

// ============================================================================
// Remuestreo lineal con estado
// ============================================================================

/// Convierte un flujo de muestras de frecuencia `origen` a `destino` con
/// interpolación lineal. Se le empujan muestras de entrada y va soltando las
/// de salida en `salida`.
struct Interpolador {
    /// Muestras de entrada que avanzan por cada muestra de salida.
    paso: f64,
    /// Posición de la próxima salida dentro del intervalo [a, b].
    t: f64,
    a: f32,
    iniciado: bool,
    salida: VecDeque<f32>,
}

impl Interpolador {
    fn nuevo(paso: f64) -> Self {
        Self {
            paso,
            t: 0.0,
            a: 0.0,
            iniciado: false,
            salida: VecDeque::new(),
        }
    }

    fn empujar(&mut self, b: f32) {
        if !self.iniciado {
            self.a = b;
            self.iniciado = true;
            return;
        }
        while self.t < 1.0 {
            let s = self.a + (b - self.a) * self.t as f32;
            self.salida.push_back(s);
            self.t += self.paso;
        }
        self.t -= 1.0;
        self.a = b;
    }
}

// ============================================================================
// Motor del callback de salida
// ============================================================================

trait MuestraSalida: Copy {
    fn desde_f32(v: f32) -> Self;
}

impl MuestraSalida for f32 {
    fn desde_f32(v: f32) -> Self {
        v.clamp(-1.0, 1.0)
    }
}

impl MuestraSalida for i16 {
    fn desde_f32(v: f32) -> Self {
        (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
    }
}

impl MuestraSalida for u16 {
    fn desde_f32(v: f32) -> Self {
        ((v.clamp(-1.0, 1.0) * 32767.0).round() as i32 + 32768) as u16
    }
}

trait MuestraEntrada {
    fn a_f32(self) -> f32;
}

impl MuestraEntrada for f32 {
    fn a_f32(self) -> f32 {
        self
    }
}

impl MuestraEntrada for i16 {
    fn a_f32(self) -> f32 {
        self as f32 / 32768.0
    }
}

impl MuestraEntrada for u16 {
    fn a_f32(self) -> f32 {
        (self as f32 - 32768.0) / 32768.0
    }
}

/// Orden para el callback de salida. Viaja por un anillo SPSC sin locks.
#[derive(Clone, Copy)]
#[allow(clippy::large_enum_variant)] // La trama PCM va inline para no asignar en el callback.
enum RenderCmd {
    Frame {
        sender: u32,
        pcm: [f32; FRAME_SAMPLES],
    },
    SetVolume {
        id: u32,
        volume: f32,
    },
    SetMaster(f32),
    SetDeafened(bool),
    Retain {
        ids: [u32; MAX_PARTICIPANTS],
        len: u8,
    },
    Reset,
}

struct PlaybackEngine {
    mixer: Mixer,
    ordenes: HeapCons<RenderCmd>,
    descartes: Arc<AtomicU64>,
    /// Último valor local de `mixer.buffer_drops` volcado al contador atómico.
    ultimos_descartes: u64,
    rate: u32,
    channels: usize,
    inter: Option<Interpolador>,
    /// Buffer reutilizado entre callbacks para no reservar memoria en el hilo
    /// de tiempo real.
    mono_out: Vec<f32>,
}

impl PlaybackEngine {
    fn new(
        mixer: Mixer,
        ordenes: HeapCons<RenderCmd>,
        descartes: Arc<AtomicU64>,
        rate: u32,
        channels: usize,
    ) -> Self {
        let inter = (rate != SAMPLE_RATE)
            .then(|| Interpolador::nuevo(SAMPLE_RATE as f64 / rate.max(1) as f64));
        Self {
            ultimos_descartes: mixer.buffer_drops,
            mixer,
            ordenes,
            descartes,
            rate,
            channels: channels.max(1),
            inter,
            mono_out: Vec::with_capacity(8192),
        }
    }

    /// Aplica una orden llegada por el anillo (siempre sin bloquear).
    fn aplicar(&mut self, cmd: RenderCmd) {
        match cmd {
            RenderCmd::Frame { sender, pcm } => {
                self.mixer.push_frame(sender, pcm);
                let total = self.mixer.buffer_drops;
                if total > self.ultimos_descartes {
                    self.descartes
                        .fetch_add(total - self.ultimos_descartes, Ordering::Relaxed);
                    self.ultimos_descartes = total;
                }
            }
            RenderCmd::SetVolume { id, volume } => self.mixer.set_volume(id, volume),
            RenderCmd::SetMaster(volumen) => self.mixer.set_master(volumen),
            RenderCmd::SetDeafened(sordo) => self.mixer.set_deafened(sordo),
            RenderCmd::Retain { ids, len } => {
                let n = usize::from(len).min(ids.len());
                self.mixer.retain_ids(&ids[..n]);
            }
            RenderCmd::Reset => self.mixer.clear_streams(),
        }
    }

    fn atender_ordenes(&mut self) {
        while let Some(cmd) = self.ordenes.try_pop() {
            self.aplicar(cmd);
        }
    }

    #[cfg(test)]
    fn de_prueba(mixer: Mixer, rate: u32, channels: usize, descartes: Arc<AtomicU64>) -> Self {
        let (tx, rx) = HeapRb::<RenderCmd>::new(8).split();
        drop(tx);
        Self::new(mixer, rx, descartes, rate, channels)
    }

    /// Genera `out.len()` muestras a la frecuencia del dispositivo.
    fn render_mono(&mut self, out: &mut [f32]) {
        if self.rate == SAMPLE_RATE {
            self.mixer.render_mono(out);
            return;
        }
        let Some(inter) = self.inter.as_mut() else {
            out.fill(0.0);
            return;
        };
        let mut escrito = 0;
        let mut bloque = [0.0f32; 480];
        while escrito < out.len() {
            if let Some(s) = inter.salida.pop_front() {
                out[escrito] = s;
                escrito += 1;
                continue;
            }
            self.mixer.render_mono(&mut bloque);
            for &b in &bloque {
                inter.empujar(b);
            }
        }
    }

    fn fill<T: MuestraSalida>(&mut self, data: &mut [T]) {
        self.atender_ordenes();
        let canales = self.channels;
        let frames = data.len() / canales;
        if frames == 0 {
            return;
        }
        let mut mono = std::mem::take(&mut self.mono_out);
        mono.clear();
        mono.resize(frames, 0.0);
        self.render_mono(&mut mono);
        for (i, marco) in data.chunks_mut(canales).enumerate() {
            let v = mono.get(i).copied().unwrap_or(0.0);
            for muestra in marco.iter_mut() {
                *muestra = T::desde_f32(v);
            }
        }
        self.mono_out = mono;
    }
}

// ============================================================================
// Captura y Opus
// ============================================================================

fn crear_encoder() -> Result<OpusEncoder, opus1::Error> {
    let mut enc = OpusEncoder::new(SampleRate::Hz48000, Channels::Mono, Application::Voip)?;
    enc.set_bitrate(Bitrate::BitsPerSecond(
        NonZeroU32::new(OPUS_BITRATE).expect("caudal distinto de cero"),
    ));
    let _ = enc.set_complexity(5);
    enc.set_vbr(true);
    enc.set_vbr_constraint(true);
    enc.set_inband_fec(InbandFec::On);
    let _ = enc.set_packet_loss_perc(10);
    Ok(enc)
}

fn crear_decoder() -> Result<OpusDecoder, opus1::Error> {
    let mut dec = OpusDecoder::new(SampleRate::Hz48000, Channels::Mono)?;
    let _ = dec.set_complexity(5);
    Ok(dec)
}

struct Captura {
    encoder: Option<OpusEncoder>,
    shared: Arc<Mutex<AudioShared>>,
    evt_tx: Sender<AudioEvent>,
    seq: u32,
    en_sala_antes: bool,
    gate_hasta: Option<Instant>,
    opus_buf: [u8; OPUS_MAX_BYTES + 1],
}

impl Captura {
    /// Procesa una trama de 20 ms a 48 kHz.
    fn procesar(&mut self, muestras: &[f32]) {
        let (ganancia, umbral, silenciado, en_sala, nivel_previo) = {
            let s = lock(&self.shared);
            (
                s.mic_gain,
                s.gate_threshold,
                s.muted || s.deafened,
                s.in_room,
                s.mic_level,
            )
        };

        let mut ganadas = [0.0f32; FRAME_SAMPLES];
        let mut suma = 0.0f64;
        for (i, &x) in muestras.iter().take(FRAME_SAMPLES).enumerate() {
            let y = x * ganancia;
            suma += (y as f64) * (y as f64);
            ganadas[i] = y.clamp(-1.0, 1.0);
        }
        let rms = (suma / muestras.len().max(1) as f64).sqrt() as f32;

        let ahora = Instant::now();
        if rms >= umbral {
            self.gate_hasta = Some(ahora + HANGOVER);
        }
        let hablando = self.gate_hasta.is_some_and(|hasta| ahora < hasta);
        let voz_activa = hablando && !silenciado;

        let nivel = (rms.sqrt() * 1.6).min(1.0);
        {
            let mut s = lock(&self.shared);
            s.mic_level = nivel_previo * 0.55 + nivel * 0.45;
            s.gate_open = voz_activa;
        }
        if rms < 0.0005 && !en_sala {
            // Sin señal y fuera de sala: no hace falta mantener la puerta.
            self.gate_hasta = None;
        }

        if !en_sala {
            self.en_sala_antes = false;
            self.seq = 0;
            return;
        }
        if !self.en_sala_antes {
            self.en_sala_antes = true;
            self.seq = 0;
            if let Some(enc) = self.encoder.as_mut() {
                enc.reset_state();
            }
        }
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;

        if voz_activa {
            let Some(enc) = self.encoder.as_mut() else {
                return;
            };
            match enc.encode(&ganadas, FRAME_SAMPLES, &mut self.opus_buf) {
                Ok(n) if n > 0 => {
                    let n = n.min(OPUS_MAX_BYTES);
                    let data = self.opus_buf[..n].to_vec();
                    {
                        let mut s = lock(&self.shared);
                        s.tx_voice_frames += 1;
                        s.tx_bytes += n as u64;
                    }
                    let _ = self.evt_tx.send(AudioEvent::Frame {
                        seq,
                        voice: true,
                        data,
                    });
                }
                _ => {
                    lock(&self.shared).encode_errors += 1;
                }
            }
        } else if seq.is_multiple_of(KEEPALIVE_EVERY) {
            let _ = self.evt_tx.send(AudioEvent::Frame {
                seq,
                voice: false,
                data: Vec::new(),
            });
        }
    }
}

/// Hilo de captura: consume bloques mono del micrófono, los lleva a 48 kHz y
/// produce tramas de 20 ms.
fn hilo_captura(
    mut rx: HeapCons<f32>,
    avisos: Receiver<()>,
    tasa_dispositivo: u32,
    shared: Arc<Mutex<AudioShared>>,
    evt_tx: Sender<AudioEvent>,
) {
    let encoder = match crear_encoder() {
        Ok(e) => Some(e),
        Err(e) => {
            let _ = evt_tx.send(AudioEvent::Log(format!(
                "[Audio] No se pudo crear el codificador Opus: {e}"
            )));
            None
        }
    };
    let mut captura = Captura {
        encoder,
        shared,
        evt_tx,
        seq: 0,
        en_sala_antes: false,
        gate_hasta: None,
        opus_buf: [0u8; OPUS_MAX_BYTES + 1],
    };
    let mut inter = (tasa_dispositivo != SAMPLE_RATE)
        .then(|| Interpolador::nuevo(tasa_dispositivo as f64 / SAMPLE_RATE as f64));
    let mut acumulado: Vec<f32> = Vec::with_capacity(FRAME_SAMPLES * 2);
    let mut bloque = [0.0f32; 512];

    loop {
        let conectado = match avisos.recv_timeout(Duration::from_millis(20)) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => true,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => false,
        };
        // Drena todo lo que haya dejado el callback de captura en el anillo.
        loop {
            let n = rx.pop_slice(&mut bloque);
            if n == 0 {
                break;
            }
            let muestras = &bloque[..n];
            if let Some(inter) = inter.as_mut() {
                for &s in muestras {
                    inter.empujar(s);
                }
                while let Some(s) = inter.salida.pop_front() {
                    acumulado.push(s);
                }
            } else {
                acumulado.extend_from_slice(muestras);
            }
            while acumulado.len() >= FRAME_SAMPLES {
                captura.procesar(&acumulado[..FRAME_SAMPLES]);
                acumulado.drain(..FRAME_SAMPLES);
            }
        }
        if !conectado {
            break;
        }
    }
}

// ============================================================================
// Decodificación de paquetes recibidos
// ============================================================================

struct Inbound {
    decoder: OpusDecoder,
    secuencia: Secuencia,
}

/// Última trama aceptada de un emisor. `cuando` permite distinguir un paquete
/// atrasado (llegó hace muy poco) de un salto real tras un parón largo.
#[derive(Default)]
struct Secuencia {
    ultimo: Option<u32>,
    cuando: Option<Instant>,
}

/// Decodifica un paquete Opus y entrega las tramas PCM al callback `emitir`.
/// Si hay un hueco pequeño de secuencia, rellena las tramas perdidas con FEC
/// (la última) y PLC (las anteriores). Devuelve `(tramas_ocultas, errores)`.
fn decodificar_paquete(
    decoder: &mut OpusDecoder,
    secuencia: &mut Secuencia,
    seq: u32,
    data: &[u8],
    emitir: &mut dyn FnMut([f32; FRAME_SAMPLES]),
) -> (u64, u64) {
    let mut ocultas = 0u64;
    let mut errores = 0u64;
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let ahora = Instant::now();

    if let Some(previo) = secuencia.ultimo {
        let salto = seq.wrapping_sub(previo);
        if salto == 0 {
            // Duplicado: la trama ya se reprodujo; repetirla sólo añade eco.
            return (0, 0);
        }
        if salto > MAX_SALTO_NORMAL {
            let llego_hace_poco = secuencia
                .cuando
                .is_some_and(|t| ahora.duration_since(t) < VENTANA_REORDEN);
            if llego_hace_poco {
                // Paquete viejo o fuera de orden: se descarta sin tocar la
                // secuencia para no falsear el siguiente hueco.
                return (0, 0);
            }
            // Salto grande tras un parón: se resincroniza aceptando la trama.
        } else if (2..=MAX_HUECO_OCULTABLE + 1).contains(&salto) {
            let perdidas = (salto - 1) as usize;
            for i in 0..perdidas {
                let es_ultima = i + 1 == perdidas;
                let resultado = if es_ultima {
                    decoder.decode_fec(data, FRAME_SAMPLES, &mut pcm)
                } else {
                    decoder.decode(&[], FRAME_SAMPLES, &mut pcm)
                };
                match resultado {
                    Ok(n) if n > 0 => {
                        let n = n.min(FRAME_SAMPLES);
                        pcm[n..].fill(0.0);
                        emitir(pcm);
                        ocultas += 1;
                    }
                    _ => {
                        // Si el paquete no traía FEC utilizable, al menos se
                        // rellena con PLC normal.
                        if let Ok(n) = decoder.decode(&[], FRAME_SAMPLES, &mut pcm) {
                            if n > 0 {
                                let n = n.min(FRAME_SAMPLES);
                                pcm[n..].fill(0.0);
                                emitir(pcm);
                                ocultas += 1;
                            } else {
                                errores += 1;
                            }
                        } else {
                            errores += 1;
                        }
                    }
                }
            }
        }
    }

    match decoder.decode(data, FRAME_SAMPLES, &mut pcm) {
        Ok(n) if n > 0 => {
            let n = n.min(FRAME_SAMPLES);
            pcm[n..].fill(0.0);
            emitir(pcm);
        }
        _ => {
            errores += 1;
        }
    }
    secuencia.ultimo = Some(seq);
    secuencia.cuando = Some(ahora);
    (ocultas, errores)
}

/// Decodifica una trama de audio recibida. `voice = false` (o sin datos) marca
/// al emisor como callado y rompe la secuencia.
///
/// Las tramas PCM se envían al callback de salida por un anillo SPSC; aquí no
/// se toca ningún lock del mezclador (que ya sólo pertenece al callback).
#[allow(clippy::too_many_arguments)]
fn ingestar(
    inbound: &mut HashMap<u32, Inbound>,
    shared: &Arc<Mutex<AudioShared>>,
    hablantes: &Arc<Mutex<HashMap<u32, Instant>>>,
    render: &mut Option<HeapProd<RenderCmd>>,
    sender: u32,
    seq: u32,
    voice: bool,
    data: &[u8],
) {
    if !voice || data.is_empty() {
        if let Some(flujo) = inbound.get_mut(&sender) {
            flujo.secuencia = Secuencia::default();
        }
        lock(hablantes).remove(&sender);
        return;
    }

    if let std::collections::hash_map::Entry::Vacant(hueco) = inbound.entry(sender) {
        match crear_decoder() {
            Ok(decoder) => {
                hueco.insert(Inbound {
                    decoder,
                    secuencia: Secuencia::default(),
                });
            }
            Err(_) => {
                lock(shared).decode_errors += 1;
                return;
            }
        }
    }
    let Some(flujo) = inbound.get_mut(&sender) else {
        return;
    };
    let mut emitidas = 0usize;
    let (ocultas, errores) = {
        let mut emitir = |pcm: [f32; FRAME_SAMPLES]| {
            emitidas += 1;
            if let Some(tx) = render.as_mut() {
                // Si el anillo está lleno se descarta la trama: es preferible
                // a bloquear el hilo de audio o acumular latencia.
                let _ = tx.try_push(RenderCmd::Frame { sender, pcm });
            }
        };
        decodificar_paquete(
            &mut flujo.decoder,
            &mut flujo.secuencia,
            seq,
            data,
            &mut emitir,
        )
    };
    if emitidas > 0 {
        lock(hablantes).insert(sender, Instant::now());
    }
    let mut s = lock(shared);
    s.rx_voice_frames += 1;
    s.plc_frames += ocultas;
    s.decode_errors += errores;
}

// ============================================================================
// Hilo de control de audio
// ============================================================================

struct Control {
    host: cpal::Host,
    shared: Arc<Mutex<AudioShared>>,
    hablantes: Arc<Mutex<HashMap<u32, Instant>>>,
    descartes: Arc<AtomicU64>,
    render: Option<HeapProd<RenderCmd>>,
    evt_tx: Sender<AudioEvent>,
    input_drops: Arc<AtomicU64>,
    input_stream: Option<cpal::Stream>,
    output_stream: Option<cpal::Stream>,
    inbound: HashMap<u32, Inbound>,
}

impl Control {
    /// Encola una orden para el callback de salida; nunca bloquea.
    fn enviar_render(&mut self, cmd: RenderCmd) {
        if let Some(tx) = self.render.as_mut() {
            let _ = tx.try_push(cmd);
        }
    }

    fn refrescar_dispositivos(&mut self) {
        let mut entradas = Vec::new();
        if let Ok(dispositivos) = self.host.input_devices() {
            for d in dispositivos {
                if let Ok(nombre) = d.name() {
                    if !entradas.contains(&nombre) {
                        entradas.push(nombre);
                    }
                }
            }
        }
        let mut salidas = Vec::new();
        if let Ok(dispositivos) = self.host.output_devices() {
            for d in dispositivos {
                if let Ok(nombre) = d.name() {
                    if !salidas.contains(&nombre) {
                        salidas.push(nombre);
                    }
                }
            }
        }
        let def_entrada = self.host.default_input_device().and_then(|d| d.name().ok());
        let def_salida = self
            .host
            .default_output_device()
            .and_then(|d| d.name().ok());
        let mut s = lock(&self.shared);
        s.input_devices = entradas;
        s.output_devices = salidas;
        s.input_default = def_entrada;
        s.output_default = def_salida;
        if let Some(sel) = &s.input_selected {
            if !s.input_devices.contains(sel) {
                s.input_selected = None;
            }
        }
        if let Some(sel) = &s.output_selected {
            if !s.output_devices.contains(sel) {
                s.output_selected = None;
            }
        }
    }

    fn abrir_entrada(&mut self) {
        self.input_stream = None;
        {
            let mut s = lock(&self.shared);
            s.input_active = None;
            s.input_format = None;
            s.input_error = None;
            s.mic_level = 0.0;
            s.gate_open = false;
        }
        if let Err(e) = self.intentar_abrir_entrada() {
            lock(&self.shared).input_error = Some(e.clone());
            let _ = self
                .evt_tx
                .send(AudioEvent::Log(format!("[Audio] Micrófono: {e}")));
        }
    }

    fn intentar_abrir_entrada(&mut self) -> Result<(), String> {
        let seleccion = lock(&self.shared).input_selected.clone();
        let device = match &seleccion {
            Some(nombre) => {
                let mut encontrado = None;
                if let Ok(dispositivos) = self.host.input_devices() {
                    for d in dispositivos {
                        if d.name().ok().as_deref() == Some(nombre.as_str()) {
                            encontrado = Some(d);
                            break;
                        }
                    }
                }
                encontrado.ok_or_else(|| format!("no se encontró el micrófono «{nombre}»"))?
            }
            None => self
                .host
                .default_input_device()
                .ok_or_else(|| "no hay micrófono predeterminado".to_string())?,
        };
        let soportado = device
            .default_input_config()
            .map_err(|e| format!("no se pudo leer su configuración: {e}"))?;
        let formato = soportado.sample_format();
        let config: StreamConfig = soportado.into();
        let canales = config.channels.max(1);
        let tasa = config.sample_rate.0;
        let nombre = device.name().unwrap_or_else(|_| "Micrófono".to_string());

        let (tx, rx) = HeapRb::<f32>::new(CAPTURE_RING).split();
        let (aviso_tx, aviso_rx) = sync_channel::<()>(1);
        let shared_hilo = Arc::clone(&self.shared);
        let evt_hilo = self.evt_tx.clone();
        std::thread::Builder::new()
            .name("vozlink-captura".to_string())
            .spawn(move || hilo_captura(rx, aviso_rx, tasa, shared_hilo, evt_hilo))
            .map_err(|e| format!("no se pudo crear el hilo de captura: {e}"))?;

        let drops = Arc::clone(&self.input_drops);
        let err_shared = Arc::clone(&self.shared);
        let stream = match formato {
            SampleFormat::F32 => {
                construir_entrada::<f32>(&device, &config, tx, aviso_tx, drops, err_shared)
            }
            SampleFormat::I16 => {
                construir_entrada::<i16>(&device, &config, tx, aviso_tx, drops, err_shared)
            }
            SampleFormat::U16 => {
                construir_entrada::<u16>(&device, &config, tx, aviso_tx, drops, err_shared)
            }
            otro => Err(format!("formato de micrófono no soportado ({otro:?})")),
        }?;
        stream
            .play()
            .map_err(|e| format!("no se pudo iniciar la captura: {e}"))?;
        self.input_stream = Some(stream);
        {
            let mut s = lock(&self.shared);
            s.input_active = Some(nombre);
            s.input_format = Some(describir_formato(tasa, canales));
        }
        Ok(())
    }

    fn abrir_salida(&mut self) {
        self.output_stream = None;
        self.render = None;
        {
            let mut s = lock(&self.shared);
            s.output_active = None;
            s.output_format = None;
            s.output_error = None;
        }
        if let Err(e) = self.intentar_abrir_salida() {
            lock(&self.shared).output_error = Some(e.clone());
            let _ = self
                .evt_tx
                .send(AudioEvent::Log(format!("[Audio] Altavoz: {e}")));
        }
    }

    fn intentar_abrir_salida(&mut self) -> Result<(), String> {
        let seleccion = lock(&self.shared).output_selected.clone();
        let device = match &seleccion {
            Some(nombre) => {
                let mut encontrado = None;
                if let Ok(dispositivos) = self.host.output_devices() {
                    for d in dispositivos {
                        if d.name().ok().as_deref() == Some(nombre.as_str()) {
                            encontrado = Some(d);
                            break;
                        }
                    }
                }
                encontrado.ok_or_else(|| format!("no se encontró el altavoz «{nombre}»"))?
            }
            None => self
                .host
                .default_output_device()
                .ok_or_else(|| "no hay altavoz predeterminado".to_string())?,
        };
        let soportado = device
            .default_output_config()
            .map_err(|e| format!("no se pudo leer su configuración: {e}"))?;
        let formato = soportado.sample_format();
        let config: StreamConfig = soportado.into();
        let canales = config.channels.max(1);
        let tasa = config.sample_rate.0;
        let nombre = device.name().unwrap_or_else(|_| "Altavoz".to_string());

        let mixer = {
            let s = lock(&self.shared);
            let mut mixer = Mixer::new();
            mixer.set_master(s.master_volume);
            mixer.set_deafened(s.deafened);
            for (&id, &volumen) in &s.peer_volumes {
                mixer.set_volume(id, volumen);
            }
            mixer
        };
        let (tx, rx) = HeapRb::<RenderCmd>::new(RENDER_QUEUE).split();
        let engine = PlaybackEngine::new(
            mixer,
            rx,
            Arc::clone(&self.descartes),
            tasa,
            canales as usize,
        );
        let err_shared = Arc::clone(&self.shared);
        let stream = match formato {
            SampleFormat::F32 => construir_salida::<f32>(&device, &config, engine, err_shared),
            SampleFormat::I16 => construir_salida::<i16>(&device, &config, engine, err_shared),
            SampleFormat::U16 => construir_salida::<u16>(&device, &config, engine, err_shared),
            otro => Err(format!("formato de altavoz no soportado ({otro:?})")),
        }?;
        stream
            .play()
            .map_err(|e| format!("no se pudo iniciar la reproducción: {e}"))?;
        self.render = Some(tx);
        self.output_stream = Some(stream);
        {
            let mut s = lock(&self.shared);
            s.output_active = Some(nombre);
            s.output_format = Some(describir_formato(tasa, canales));
        }
        Ok(())
    }

    fn ejecutar(&mut self, cmd: AudioCmd) -> bool {
        match cmd {
            AudioCmd::Shutdown => return false,
            AudioCmd::RefreshDevices => {
                self.refrescar_dispositivos();
                // Reabrir si no hay stream, si falló, o si la selección ya no
                // coincide con lo que está abierto. Con el predeterminado
                // (selección `None`) y un stream sano no se toca nada.
                let (reabrir_entrada, reabrir_salida) = {
                    let s = lock(&self.shared);
                    let entrada = s.input_active.is_none()
                        || s.input_error.is_some()
                        || matches!(
                            (&s.input_selected, &s.input_active),
                            (Some(sel), Some(activo)) if sel != activo
                        );
                    let salida = s.output_active.is_none()
                        || s.output_error.is_some()
                        || matches!(
                            (&s.output_selected, &s.output_active),
                            (Some(sel), Some(activo)) if sel != activo
                        );
                    (entrada, salida)
                };
                if reabrir_entrada {
                    self.abrir_entrada();
                }
                if reabrir_salida {
                    self.abrir_salida();
                }
            }
            AudioCmd::SetInputDevice(sel) => {
                lock(&self.shared).input_selected = sel;
                self.refrescar_dispositivos();
                self.abrir_entrada();
            }
            AudioCmd::SetOutputDevice(sel) => {
                lock(&self.shared).output_selected = sel;
                self.refrescar_dispositivos();
                self.abrir_salida();
            }
            AudioCmd::SetMuted(m) => lock(&self.shared).muted = m,
            AudioCmd::SetDeafened(d) => {
                lock(&self.shared).deafened = d;
                self.enviar_render(RenderCmd::SetDeafened(d));
            }
            AudioCmd::SetInRoom(v) => {
                let mut s = lock(&self.shared);
                s.in_room = v;
                if !v {
                    s.gate_open = false;
                }
            }
            AudioCmd::SetMicGain(g) => {
                let db = g.clamp(
                    10f32.powf(MIC_GAIN_MIN_DB / 20.0),
                    10f32.powf(MIC_GAIN_MAX_DB / 20.0),
                );
                lock(&self.shared).mic_gain = db;
            }
            AudioCmd::SetMasterVolume(v) => {
                let v = v.clamp(0.0, VOLUME_MAX);
                lock(&self.shared).master_volume = v;
                self.enviar_render(RenderCmd::SetMaster(v));
            }
            AudioCmd::SetGateThreshold(v) => {
                let min = 10f32.powf(GATE_DB_MIN / 20.0);
                let max = 10f32.powf(GATE_DB_MAX / 20.0);
                lock(&self.shared).gate_threshold = v.clamp(min, max);
            }
            AudioCmd::SetPeerVolume { id, volume } => {
                let v = volume.clamp(0.0, VOLUME_MAX);
                lock(&self.shared).peer_volumes.insert(id, v);
                self.enviar_render(RenderCmd::SetVolume { id, volume: v });
            }
            AudioCmd::SetRoster(ids) => {
                let conjunto: HashSet<u32> = ids.into_iter().collect();
                self.inbound.retain(|id, _| conjunto.contains(id));
                lock(&self.hablantes).retain(|id, _| conjunto.contains(id));
                lock(&self.shared)
                    .peer_volumes
                    .retain(|id, _| conjunto.contains(id));
                let mut lista = [0u32; MAX_PARTICIPANTS];
                let mut len = 0usize;
                for id in &conjunto {
                    if len == MAX_PARTICIPANTS {
                        break;
                    }
                    lista[len] = *id;
                    len += 1;
                }
                self.enviar_render(RenderCmd::Retain {
                    ids: lista,
                    len: len as u8,
                });
            }
            AudioCmd::Ingest {
                sender,
                seq,
                voice,
                data,
            } => {
                ingestar(
                    &mut self.inbound,
                    &self.shared,
                    &self.hablantes,
                    &mut self.render,
                    sender,
                    seq,
                    voice,
                    &data,
                );
            }
            AudioCmd::ResetPlayback => {
                self.inbound.clear();
                lock(&self.hablantes).clear();
                // Los volúmenes por persona son de la sesión: el participante
                // 2 de la próxima sala no hereda los del 2 de la anterior.
                self.enviar_render(RenderCmd::Reset);
                let mut s = lock(&self.shared);
                s.peer_volumes.clear();
                s.rx_voice_frames = 0;
                s.plc_frames = 0;
                s.decode_errors = 0;
                s.tx_voice_frames = 0;
                s.tx_bytes = 0;
                s.encode_errors = 0;
                s.in_room = false;
                s.gate_open = false;
            }
        }
        true
    }
}

fn describir_formato(tasa: u32, canales: u16) -> String {
    format!(
        "{:.1} kHz · {}",
        tasa as f32 / 1000.0,
        match canales {
            1 => "mono".to_string(),
            2 => "estéreo".to_string(),
            n => format!("{n} canales"),
        }
    )
}

fn construir_entrada<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut tx: HeapProd<f32>,
    aviso_tx: SyncSender<()>,
    drops: Arc<AtomicU64>,
    err_shared: Arc<Mutex<AudioShared>>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + MuestraEntrada + 'static,
{
    let canales = config.channels.max(1) as usize;
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _| {
                if data.is_empty() {
                    return;
                }
                for marco in data.chunks(canales) {
                    let mut suma = 0.0f32;
                    for &s in marco {
                        suma += s.a_f32();
                    }
                    if tx.try_push(suma / marco.len().max(1) as f32).is_err() {
                        drops.fetch_add(1, Ordering::Relaxed);
                    }
                }
                // Despierta al hilo de captura; si ya hay un aviso pendiente,
                // no hace falta otro.
                let _ = aviso_tx.try_send(());
            },
            move |e| {
                if let Ok(mut s) = err_shared.lock() {
                    s.input_error = Some(format!("Error del micrófono: {e}"));
                }
            },
            None,
        )
        .map_err(|e| format!("no se pudo abrir la captura: {e}"))
}

fn construir_salida<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut engine: PlaybackEngine,
    err_shared: Arc<Mutex<AudioShared>>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + MuestraSalida + 'static,
{
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| engine.fill(data),
            move |e| {
                if let Ok(mut s) = err_shared.lock() {
                    s.output_error = Some(format!("Error del altavoz: {e}"));
                }
            },
            None,
        )
        .map_err(|e| format!("no se pudo abrir el altavoz: {e}"))
}

fn audio_thread(
    cmd_rx: Receiver<AudioCmd>,
    evt_tx: Sender<AudioEvent>,
    shared: Arc<Mutex<AudioShared>>,
    hablantes: Arc<Mutex<HashMap<u32, Instant>>>,
    descartes: Arc<AtomicU64>,
    input_drops: Arc<AtomicU64>,
) {
    let mut control = Control {
        host: cpal::default_host(),
        shared,
        hablantes,
        descartes,
        render: None,
        evt_tx,
        input_drops,
        input_stream: None,
        output_stream: None,
        inbound: HashMap::new(),
    };

    control.refrescar_dispositivos();
    control.abrir_entrada();
    control.abrir_salida();

    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(10)) {
            Ok(cmd) => {
                if !control.ejecutar(cmd) {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        // Vaciar lo que se haya acumulado sin demorar el siguiente ciclo.
        loop {
            match cmd_rx.try_recv() {
                Ok(cmd) => {
                    if !control.ejecutar(cmd) {
                        control.input_stream = None;
                        control.output_stream = None;
                        return;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    control.input_stream = None;
                    control.output_stream = None;
                    return;
                }
            }
        }
    }
    // Soltar los streams antes de salir del hilo que los creó.
    control.input_stream = None;
    control.output_stream = None;
}

/// Lanza el hilo de audio y devuelve el asa y el receptor de eventos.
pub fn spawn() -> (AudioHandle, Receiver<AudioEvent>) {
    let (cmd_tx, cmd_rx) = channel::<AudioCmd>();
    let (evt_tx, evt_rx) = channel::<AudioEvent>();

    let shared = Arc::new(Mutex::new(AudioShared::inicial()));
    let hablantes = Arc::new(Mutex::new(HashMap::new()));
    let descartes = Arc::new(AtomicU64::new(0));
    let input_drops = lock(&shared).input_drops.clone();

    let shared_hilo = Arc::clone(&shared);
    let hablantes_hilo = Arc::clone(&hablantes);
    let descartes_hilo = Arc::clone(&descartes);
    let _ = std::thread::Builder::new()
        .name("vozlink-audio".to_string())
        .spawn(move || {
            audio_thread(
                cmd_rx,
                evt_tx,
                shared_hilo,
                hablantes_hilo,
                descartes_hilo,
                input_drops,
            )
        });

    (
        AudioHandle {
            cmd_tx,
            shared,
            hablantes,
            descartes,
        },
        evt_rx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tono(freq: f32, fase: &mut f32) -> [f32; FRAME_SAMPLES] {
        let mut out = [0.0f32; FRAME_SAMPLES];
        for s in &mut out {
            *s = (fase.sin()) * 0.4;
            *fase += 2.0 * std::f32::consts::PI * freq / SAMPLE_RATE as f32;
            if *fase > 2.0 * std::f32::consts::PI {
                *fase -= 2.0 * std::f32::consts::PI;
            }
        }
        out
    }

    #[test]
    fn limitar_suave_acota_y_respeta_el_nivel_bajo() {
        assert!((limitar_suave(0.1) - 0.1).abs() < 0.002);
        assert!(limitar_suave(10.0) <= 1.0);
        assert!(limitar_suave(-10.0) >= -1.0);
        assert_eq!(limitar_suave(0.0), 0.0);
    }

    #[test]
    fn mezclador_suma_con_volumen_y_sin_audio_da_silencio() {
        let mut mixer = Mixer::new();
        mixer.set_master(1.0);
        mixer.set_volume(2, 0.5);
        for _ in 0..4 {
            mixer.push_frame(2, [0.4; FRAME_SAMPLES]);
        }
        let mut out = vec![0.0; FRAME_SAMPLES * 2];
        mixer.render_mono(&mut out);
        // 0.4 * 0.5 = 0.2, pasado por el limitador suave.
        let esperado = limitar_suave(0.2);
        assert!((out[0] - esperado).abs() < 1e-5);
        assert!((out[FRAME_SAMPLES] - esperado).abs() < 1e-5);

        mixer.set_deafened(true);
        mixer.push_frame(2, [0.4; FRAME_SAMPLES]);
        mixer.push_frame(2, [0.4; FRAME_SAMPLES]);
        let mut sordo = vec![0.0; FRAME_SAMPLES];
        mixer.render_mono(&mut sordo);
        assert!(sordo.iter().all(|&v| v == 0.0));

        let mut vacio = Mixer::new();
        let mut silencio = vec![1.0; FRAME_SAMPLES + 7];
        vacio.render_mono(&mut silencio);
        assert!(silencio.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn mezclador_descarta_lo_mas_viejo_y_respeta_el_roster() {
        let mut mixer = Mixer::new();
        for i in 0..(MAX_BUFFER_FRAMES + 3) {
            mixer.push_frame(7, [i as f32 * 0.001; FRAME_SAMPLES]);
        }
        assert_eq!(mixer.buffer_drops, 3);
        assert_eq!(mixer.frames_de(7), Some(MAX_BUFFER_FRAMES));

        mixer.set_volume(2, 0.5);
        mixer.retain_ids(&[2, 3]);
        assert_eq!(mixer.frames_de(7), None, "el que ya no está se descarta");
        assert_eq!(mixer.volume(2), 0.5, "el volumen del que sigue se conserva");
        assert_eq!(mixer.volume(3), 1.0);

        mixer.retain_ids(&[]);
        assert_eq!(mixer.volume(2), 1.0, "el volumen se limpia con el roster");
    }

    #[test]
    fn hablantes_activos_caducan() {
        let ahora = Instant::now();
        let mut mapa = HashMap::new();
        mapa.insert(7u32, ahora);
        mapa.insert(8u32, ahora - SPEAKING_HOLD);
        let activos = hablantes_activos(&mapa, ahora);
        assert!(activos.contains(&7));
        assert!(!activos.contains(&8));
    }

    #[test]
    fn interpolador_a_44k_no_se_cuelga_y_da_la_mitad() {
        let mut mixer = Mixer::new();
        for _ in 0..20 {
            mixer.push_frame(1, [0.3; FRAME_SAMPLES]);
        }
        let descartes = Arc::new(AtomicU64::new(0));
        let mut engine = PlaybackEngine::de_prueba(mixer, 44_100, 2, descartes);
        // 4410 marcos estéreo = 8820 muestras intercaladas.
        let mut data = vec![0.0f32; 4410 * 2];
        engine.fill(&mut data);
        // 100 ms de tono constante: todas las muestras deben ser positivas.
        assert!(data[1000] > 0.05);
        assert!(data[8820 - 2] > 0.05);
        // Mismo nº de muestras en ambos canales.
        assert_eq!(data[0], data[1]);

        // A 96 kHz el motor también genera el doble de muestras sin atascarse.
        let mut mixer96 = Mixer::new();
        for _ in 0..20 {
            mixer96.push_frame(1, [0.3; FRAME_SAMPLES]);
        }
        let mut engine96 =
            PlaybackEngine::de_prueba(mixer96, 96_000, 1, Arc::new(AtomicU64::new(0)));
        let mut data96 = vec![0.0f32; 960];
        engine96.fill(&mut data96);
        assert!(data96[500] > 0.05);
    }

    #[test]
    fn el_motor_de_salida_aplica_ordenes_del_anillo_sin_locks() {
        let (mut tx, rx) = HeapRb::<RenderCmd>::new(32).split();
        let frames = MAX_BUFFER_FRAMES + 4;
        for i in 0..frames {
            let pcm = [0.01 * (i + 1) as f32; FRAME_SAMPLES];
            assert!(tx.try_push(RenderCmd::Frame { sender: 2, pcm }).is_ok());
        }
        let descartes = Arc::new(AtomicU64::new(0));
        let mut engine =
            PlaybackEngine::new(Mixer::new(), rx, Arc::clone(&descartes), SAMPLE_RATE, 1);
        let mut salida = vec![0.0f32; FRAME_SAMPLES * 2];
        engine.fill(&mut salida);
        // Las órdenes se aplicaron y el jitter buffer contó sus descartes.
        assert_eq!(descartes.load(Ordering::Relaxed), 4);
        assert!(salida.iter().any(|&v| v > 0.0));

        // Silencio maestro llegado por el anillo: la siguiente trama sale a 0.
        assert!(tx.try_push(RenderCmd::SetMaster(0.0)).is_ok());
        let mut silencio = vec![1.0f32; FRAME_SAMPLES];
        engine.fill(&mut silencio);
        assert!(silencio.iter().all(|&v| v == 0.0));

        // Retirar al participante descarta lo que quedaba encolado.
        assert!(tx
            .try_push(RenderCmd::Retain {
                ids: [9; MAX_PARTICIPANTS],
                len: 1,
            })
            .is_ok());
        assert!(tx.try_push(RenderCmd::SetMaster(1.0)).is_ok());
        let mut tras_retain = vec![1.0f32; FRAME_SAMPLES];
        engine.fill(&mut tras_retain);
        assert!(tras_retain.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn captura_silencia_no_emite_y_con_voz_codifica() {
        let shared = Arc::new(Mutex::new(AudioShared::inicial()));
        {
            let mut s = lock(&shared);
            s.in_room = true;
            s.gate_threshold = 0.01;
        }
        let (evt_tx, evt_rx) = channel();
        let mut captura = Captura {
            encoder: Some(crear_encoder().expect("encoder")),
            shared: Arc::clone(&shared),
            evt_tx,
            seq: 0,
            en_sala_antes: false,
            gate_hasta: None,
            opus_buf: [0u8; OPUS_MAX_BYTES + 1],
        };
        // Silencio: no debe salir nada durante las primeras 24 tramas.
        for _ in 0..24 {
            captura.procesar(&[0.0; FRAME_SAMPLES]);
        }
        assert!(evt_rx.try_recv().is_err());
        assert!(!lock(&shared).gate_open);

        // Tono audible: la puerta se abre y se codifica.
        let mut fase = 0.0f32;
        for _ in 0..3 {
            let t = tono(220.0, &mut fase);
            captura.procesar(&t);
        }
        let mut tramas = Vec::new();
        while let Ok(ev) = evt_rx.try_recv() {
            tramas.push(ev);
        }
        assert!(!tramas.is_empty());
        assert!(
            matches!(&tramas[0], AudioEvent::Frame { voice: true, data, .. } if !data.is_empty())
        );
        assert!(lock(&shared).gate_open);
        assert!(lock(&shared).tx_voice_frames >= 1);

        // Al silenciar deja de emitir voz; el nivel de micro sigue vivo.
        lock(&shared).muted = true;
        let antes = lock(&shared).tx_voice_frames;
        for _ in 0..2 {
            let t = tono(220.0, &mut fase);
            captura.procesar(&t);
        }
        assert_eq!(lock(&shared).tx_voice_frames, antes);
        assert!(!lock(&shared).gate_open);
    }

    #[test]
    fn opus_ida_y_vuelta_con_perdida_usa_fec_o_plc() {
        let mut enc = crear_encoder().expect("encoder");
        let mut fase = 0.0f32;
        let mut paquetes = Vec::new();
        // Nueve tramas: con la oculta suman diez, justo el tope del jitter
        // buffer, así no se descarta ninguna.
        for _ in 0..9 {
            let t = tono(300.0, &mut fase);
            let mut buf = [0u8; OPUS_MAX_BYTES + 1];
            let n = enc.encode(&t, FRAME_SAMPLES, &mut buf).expect("encode");
            paquetes.push(buf[..n].to_vec());
        }
        // Todos los paquetes caben en el protocolo.
        assert!(paquetes.iter().all(|p| p.len() <= OPUS_MAX_BYTES));

        let mut dec = crear_decoder().expect("decoder");
        let mut secuencia = Secuencia::default();
        let mut total_ocultas = 0;
        let mut total_errores = 0;
        let mut total_frames = 0usize;
        for (i, paquete) in paquetes.iter().enumerate() {
            if i == 4 {
                // Se pierde la trama 5: el receptor la reconstruye al llegar la 6.
                continue;
            }
            let seq = i as u32 + 1;
            let mut emitir = |_pcm: [f32; FRAME_SAMPLES]| total_frames += 1;
            let (ocultas, errores) =
                decodificar_paquete(&mut dec, &mut secuencia, seq, paquete, &mut emitir);
            total_ocultas += ocultas;
            total_errores += errores;
        }
        assert_eq!(total_errores, 0, "Opus no debería fallar al decodificar");
        assert_eq!(total_ocultas, 1, "el hueco de una trama se rellena una vez");
        // 8 recibidas + 1 oculta = 9 tramas entregadas.
        assert_eq!(total_frames, 9);
    }

    #[test]
    fn duplicados_y_paquetes_atrasados_no_ensucian_la_secuencia() {
        let mut enc = crear_encoder().expect("encoder");
        let mut fase = 0.0f32;
        let mut paquetes = Vec::new();
        for _ in 0..5 {
            let t = tono(300.0, &mut fase);
            let mut buf = [0u8; OPUS_MAX_BYTES + 1];
            let n = enc.encode(&t, FRAME_SAMPLES, &mut buf).expect("encode");
            paquetes.push(buf[..n].to_vec());
        }

        let mut dec = crear_decoder().expect("decoder");
        let mut secuencia = Secuencia::default();
        let mut total = 0usize;
        let mut decodificar = |seq: u32, total: &mut usize| {
            let mut emitir = |_pcm: [f32; FRAME_SAMPLES]| *total += 1;
            decodificar_paquete(
                &mut dec,
                &mut secuencia,
                seq,
                &paquetes[(seq - 1) as usize],
                &mut emitir,
            )
        };

        // 1, 2, 3 en orden.
        for seq in 1..=3 {
            assert_eq!(decodificar(seq, &mut total), (0, 0));
        }
        assert_eq!(total, 3);

        // Un duplicado y un paquete viejo se ignoran por completo.
        assert_eq!(decodificar(3, &mut total), (0, 0));
        assert_eq!(decodificar(2, &mut total), (0, 0));
        assert_eq!(total, 3);

        // La trama 4 sigue siendo la siguiente: no se inventa un hueco ni PLC.
        assert_eq!(decodificar(4, &mut total), (0, 0));
        assert_eq!(total, 4);
        assert_eq!(secuencia.ultimo, Some(4));
    }
}
