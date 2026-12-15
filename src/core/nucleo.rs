//! Hilo del núcleo: el envoltorio que conecta la máquina de estados con los
//! canales de la interfaz, de Steam y del audio.

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use eframe::egui;

use crate::audio::{self, AudioEvent, AudioHandle};
use crate::core::estado::EstadoSala;
use crate::core::modelo::{AppView, CoreCmd};
use crate::core::{Nivel, MAX_LOTE, REFRESH_INTERVAL, TICK};
use crate::steam::{self, SteamCmd, SteamEvent};
use crate::steam_bootstrap;

/// Asa de la interfaz con el núcleo.
#[derive(Clone)]
pub struct CoreHandle {
    pub cmd_tx: Sender<CoreCmd>,
    pub view: Arc<Mutex<AppView>>,
    pub audio: AudioHandle,
}

impl CoreHandle {
    pub fn enviar(&self, cmd: CoreCmd) {
        let _ = self.cmd_tx.send(cmd);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

struct Nucleo {
    ctx: egui::Context,
    view: Arc<Mutex<AppView>>,
    cmd_rx: Receiver<CoreCmd>,
    audio: AudioHandle,
    audio_rx: Receiver<AudioEvent>,
    steam_tx: Option<Sender<SteamCmd>>,
    steam_rx: Option<Receiver<SteamEvent>>,
    estado: EstadoSala,
    sucio: bool,
    ultima_publicacion: Instant,
}

impl Nucleo {
    /// Manda al audio y a Steam los efectos que haya dejado la máquina de
    /// estados desde la última llamada.
    fn volcar_efectos(&mut self) {
        for cmd in self.estado.tomar_audio() {
            self.audio.send(cmd);
        }
        for cmd in self.estado.tomar_steam() {
            if let Some(tx) = &self.steam_tx {
                let _ = tx.send(cmd);
            }
        }
    }

    fn publicar_vista(&mut self, ahora: Instant) {
        let audio = self.audio.shared();
        let hablantes = self.audio.active_speakers();
        let descartes = self.audio.buffer_drops();
        let vista = self.estado.vista(&audio, &hablantes, descartes);
        *lock(&self.view) = vista;
        self.ultima_publicacion = ahora;
        self.sucio = false;
        self.ctx.request_repaint();
    }

    fn publicar_si_toca(&mut self, ahora: Instant) {
        if self.sucio || ahora.duration_since(self.ultima_publicacion) >= REFRESH_INTERVAL {
            self.publicar_vista(ahora);
        }
    }

    /// Vacía los canales de entrada sin bloquear. Devuelve `false` si la
    /// máquina de estados ha pedido apagarse.
    fn drenar(&mut self) -> bool {
        let mut comandos = Vec::new();
        for _ in 0..MAX_LOTE {
            match self.cmd_rx.try_recv() {
                Ok(c) => comandos.push(c),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        if !comandos.is_empty() {
            self.sucio = true;
        }
        for cmd in comandos {
            self.estado.procesar_cmd(cmd);
            if self.estado.apagar() {
                self.volcar_efectos();
                return false;
            }
        }

        let mut eventos_audio = Vec::new();
        for _ in 0..MAX_LOTE {
            match self.audio_rx.try_recv() {
                Ok(e) => eventos_audio.push(e),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        if !eventos_audio.is_empty() {
            self.sucio = true;
        }
        for ev in eventos_audio {
            self.estado.procesar_audio(ev);
        }

        if let Some(rx) = &self.steam_rx {
            let mut eventos = Vec::new();
            for _ in 0..MAX_LOTE {
                match rx.try_recv() {
                    Ok(e) => eventos.push(e),
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            }
            if !eventos.is_empty() {
                self.sucio = true;
            }
            for ev in eventos {
                self.estado.procesar_steam(ev);
            }
        }
        self.volcar_efectos();
        !self.estado.apagar()
    }

    fn ejecutar(mut self) {
        // 1. Cliente embebido de Steam: las tres DLL de Valve junto al .exe.
        let reporte = steam_bootstrap::prepare_environment();
        for linea in &reporte.messages {
            self.estado.registrar(Nivel::Info, linea.clone());
        }
        if reporte.ready {
            let (steam_tx, steam_rx) = steam::spawn();
            self.steam_tx = Some(steam_tx);
            self.steam_rx = Some(steam_rx);
        } else {
            self.estado.marcar_entorno_no_listo(
                "Faltan DLL del cliente embebido de Steam junto al ejecutable.",
            );
        }
        self.sucio = true;

        while !self.estado.apagar() {
            match self.cmd_rx.recv_timeout(TICK) {
                Ok(cmd) => {
                    self.sucio = true;
                    self.estado.procesar_cmd(cmd);
                    self.volcar_efectos();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    self.estado.procesar_cmd(CoreCmd::Apagar);
                    self.volcar_efectos();
                    break;
                }
            }
            if self.estado.apagar() {
                break;
            }
            if !self.drenar() {
                break;
            }
            self.estado.tick(Instant::now());
            self.volcar_efectos();
            if self.estado.apagar() {
                break;
            }
            self.publicar_si_toca(Instant::now());
        }
    }
}

/// Lanza el hilo del núcleo y devuelve el asa para la interfaz.
pub fn spawn(ctx: egui::Context) -> CoreHandle {
    let (cmd_tx, cmd_rx) = channel::<CoreCmd>();
    let view = Arc::new(Mutex::new(AppView::inicial()));
    let (audio, audio_rx) = audio::spawn();

    let nucleo = Nucleo {
        ctx,
        view: Arc::clone(&view),
        cmd_rx,
        audio: audio.clone(),
        audio_rx,
        steam_tx: None,
        steam_rx: None,
        estado: EstadoSala::nueva(),
        sucio: true,
        ultima_publicacion: Instant::now() - REFRESH_INTERVAL,
    };

    let _ = std::thread::Builder::new()
        .name("vozlink-nucleo".to_string())
        .spawn(move || nucleo.ejecutar());

    CoreHandle {
        cmd_tx,
        view,
        audio,
    }
}
