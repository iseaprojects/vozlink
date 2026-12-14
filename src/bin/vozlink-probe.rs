//! Sonda sin interfaz de VozLink: prueba de extremo a extremo por Steam real.
//!
//! Usa el mismo núcleo, el mismo hilo de Steam y el mismo hilo de audio que la
//! ventana (`vozlink::core::spawn`), pero sin egui visible. Cada proceso abre
//! su propio GameServer anónimo (AppID 480) y habla con los demás por SDR.
//!
//! Modos:
//!   vozlink-probe suite
//!       Lanza procesos hijos (un anfitrión y varios invitados) y comprueba:
//!       creación de sala, rechazo por PIN, entrada de dos invitados, RTT de
//!       aplicación, ruta forzada por relay, expulsión, bloqueo, reintento
//!       bloqueado, desbloqueo, salida voluntaria (BYE) y cierre de sala.
//!   vozlink-probe host  --nick N [--sala S] [--pin P]
//!   vozlink-probe guest --nick N --codigo C [--pin P] [--relay] [--salir-al-rechazo]
//!       Procesos hijos que hablan por stdin/stdout con la suite.

use std::io::{BufRead, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vozlink::core::{spawn, AppView, CoreCmd, CoreHandle, Fase, SteamUi};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let codigo = match args.first().map(String::as_str) {
        Some("host") => hijo(true, &args[1..]),
        Some("guest") => hijo(false, &args[1..]),
        Some("suite") | None => suite(),
        Some(otro) => {
            eprintln!("modo desconocido: {otro}");
            2
        }
    };
    std::process::exit(codigo);
}

fn opcion(args: &[String], nombre: &str) -> Option<String> {
    args.iter()
        .position(|a| a == nombre)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn bandera(args: &[String], nombre: &str) -> bool {
    args.iter().any(|a| a == nombre)
}

// ============================================================================
// Procesos hijos (un participante real cada uno)
// ============================================================================

#[derive(Default)]
struct Seguimiento {
    fase_vista: Option<Fase>,
    roster: Option<String>,
    aviso_actual: Option<String>,
    enlace: Option<String>,
    pings: Option<String>,
    rutas: Option<String>,
    bloqueados: Option<usize>,
    identidad_impresa: bool,
}

impl Seguimiento {
    fn nuevo() -> Self {
        Self {
            fase_vista: Some(Fase::Lobby),
            roster: Some("0 ".to_string()),
            bloqueados: Some(0),
            ..Self::default()
        }
    }

    fn actualizar(&mut self, v: &AppView) {
        if v.fase != Fase::EnSala {
            self.identidad_impresa = false;
        }

        // El aviso va antes que la fase: cuando una sala se cierra o alguien
        // es expulsado, el núcleo deja el aviso y vuelve al lobby a la vez.
        let aviso = v.aviso.as_ref().map(|a| a.texto.clone());
        if self.aviso_actual != aviso {
            self.aviso_actual = aviso;
            if let Some(texto) = &self.aviso_actual {
                println!("AVISO {texto}");
            }
        }

        if self.fase_vista != Some(v.fase) {
            self.fase_vista = Some(v.fase);
            println!("FASE {}", nombre_fase(v.fase));
        }

        if v.fase == Fase::EnSala && !self.identidad_impresa {
            self.identidad_impresa = true;
            println!(
                "IDENTIDAD id={} host={}",
                v.mi_id.unwrap_or(0),
                v.id_anfitrion
            );
        }

        let mut partes = Vec::new();
        for p in &v.participantes {
            let mut flags = String::new();
            if p.es_anfitrion {
                flags.push('H');
            }
            if p.es_yo {
                flags.push('Y');
            }
            if p.silenciado {
                flags.push('M');
            }
            if p.ensordecido {
                flags.push('D');
            }
            partes.push(format!("{}:{}:{}", p.id, p.nombre, flags));
        }
        let firma_roster = format!("{} {}", v.participantes.len(), partes.join(","));
        if self.roster.as_deref() != Some(firma_roster.as_str()) {
            self.roster = Some(firma_roster.clone());
            println!("ROSTER {firma_roster}");
        }

        if self.bloqueados != Some(v.bloqueados.len()) {
            self.bloqueados = Some(v.bloqueados.len());
            println!("BLOQUEADOS {}", v.bloqueados.len());
        }

        if let Some(e) = &v.enlace_propio {
            let ruta = match e.relay {
                Some(true) => "relay",
                Some(false) => "directo",
                None => "desconocida",
            };
            // Los pings fluctúan cada pocos segundos; se informan aparte con
            // PINGS y aquí sólo se anuncia la ruta y el puerto virtual.
            let firma = format!(
                "ruta={} vport={} ping={} ping_t={}",
                ruta,
                e.vport.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
                e.ping_ms
                    .map(|x| (x / 25 * 25).to_string())
                    .unwrap_or_else(|| "-".into()),
                e.ping_transporte_ms
                    .map(|x| (x / 25 * 25).to_string())
                    .unwrap_or_else(|| "-".into())
            );
            if self.enlace.as_deref() != Some(firma.as_str()) {
                self.enlace = Some(firma.clone());
                println!("ENLACE {firma}");
            }
        }

        let mut pings: Vec<(u32, u32)> = v
            .participantes
            .iter()
            .filter_map(|p| p.ping_ms.map(|ms| (p.id, ms)))
            .collect();
        pings.sort_unstable();
        if !pings.is_empty() {
            let firma = pings
                .iter()
                .map(|(id, ms)| format!("{id}:{ms}"))
                .collect::<Vec<_>>()
                .join(",");
            if self.pings.as_deref() != Some(firma.as_str()) {
                self.pings = Some(firma.clone());
                println!("PINGS {firma}");
            }
        }

        let mut rutas: Vec<(u32, String)> = v
            .participantes
            .iter()
            .filter_map(|p| {
                p.relay.map(|r| {
                    (
                        p.id,
                        format!(
                            "{}:{}/{}",
                            p.id,
                            if r { "relay" } else { "directo" },
                            p.vport.map(|x| x.to_string()).unwrap_or_else(|| "-".into())
                        ),
                    )
                })
            })
            .collect();
        rutas.sort_by_key(|(id, _)| *id);
        if !rutas.is_empty() {
            let firma = rutas
                .into_iter()
                .map(|(_, s)| s)
                .collect::<Vec<_>>()
                .join(",");
            if self.rutas.as_deref() != Some(firma.as_str()) {
                self.rutas = Some(firma.clone());
                println!("RUTAS {firma}");
            }
        }
    }
}

fn nombre_fase(fase: Fase) -> &'static str {
    match fase {
        Fase::Lobby => "Lobby",
        Fase::Uniendo => "Uniendo",
        Fase::EnSala => "EnSala",
    }
}

fn esperar_steam(core: &CoreHandle, limite: Duration) -> Option<(String, u64)> {
    let inicio = Instant::now();
    loop {
        {
            let v = lock(&core.view);
            match &v.steam {
                SteamUi::Ready { id, code } => return Some((code.clone(), *id)),
                SteamUi::Failed(motivo) => {
                    println!("ERROR steam_falló: {motivo}");
                    return None;
                }
                SteamUi::Starting => {}
            }
        }
        if inicio.elapsed() >= limite {
            println!("ERROR steam_tiempo_agotado");
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn hijo(es_host: bool, args: &[String]) -> i32 {
    let nick = opcion(args, "--nick")
        .unwrap_or_else(|| if es_host { "Anfitrión" } else { "Invitado" }.to_string());

    let ctx = eframe::egui::Context::default();
    let core = spawn(ctx);

    // Órdenes de la suite por stdin, en un hilo aparte para no bloquear el bucle.
    let (tx_lineas, rx_lineas) = channel::<String>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for linea in stdin.lock().lines() {
            match linea {
                Ok(l) => {
                    if tx_lineas.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx_lineas.send("__fin__".to_string());
    });

    let Some((codigo_steam, steam_id)) = esperar_steam(&core, Duration::from_secs(45)) else {
        return 1;
    };
    println!("LISTO Steam {codigo_steam} {steam_id}");

    // Datos para que un invitado pueda reintentar la unión con el mismo
    // proceso (y por tanto el mismo SteamID anónimo).
    let mut datos_union: Option<(String, String, String, bool)> = None;
    if es_host {
        let sala = opcion(args, "--sala").unwrap_or_else(|| "Sala de prueba".to_string());
        let pin = opcion(args, "--pin").unwrap_or_default();
        core.enviar(CoreCmd::CrearSala {
            nombre: nick,
            sala,
            pin,
        });
    } else {
        let codigo = opcion(args, "--codigo").unwrap_or_default();
        let pin = opcion(args, "--pin").unwrap_or_default();
        let relay = bandera(args, "--relay");
        datos_union = Some((nick.clone(), codigo.clone(), pin.clone(), relay));
        core.enviar(CoreCmd::UnirseSala {
            nombre: nick,
            codigo,
            pin,
            forzar_relay: relay,
        });
    }

    let salir_al_rechazo = bandera(args, "--salir-al-rechazo");
    let mut seg = Seguimiento::nuevo();
    let mut salir_pedido = false;
    let mut intento_iniciado = false;

    loop {
        loop {
            match rx_lineas.try_recv() {
                Ok(linea) => {
                    let l = linea.trim();
                    if l == "__fin__" {
                        core.enviar(CoreCmd::Apagar);
                        std::thread::sleep(Duration::from_millis(300));
                        return 0;
                    }
                    if l == "estado" {
                        let v = lock(&core.view).clone();
                        let nombres = v
                            .participantes
                            .iter()
                            .map(|p| p.nombre.clone())
                            .collect::<Vec<_>>()
                            .join(",");
                        let mut rutas: Vec<String> = v
                            .participantes
                            .iter()
                            .filter_map(|p| {
                                p.relay.map(|r| {
                                    format!(
                                        "{}:{}/{}",
                                        p.id,
                                        if r { "relay" } else { "directo" },
                                        p.vport
                                            .map(|x| x.to_string())
                                            .unwrap_or_else(|| "-".into())
                                    )
                                })
                            })
                            .collect();
                        rutas.sort();
                        let mut pings: Vec<String> = v
                            .participantes
                            .iter()
                            .filter_map(|p| p.ping_ms.map(|ms| format!("{}:{}", p.id, ms)))
                            .collect();
                        pings.sort();
                        println!(
                            "AHORA fase={} roster={} bloqueados={} nombres={} rutas={} pings={}",
                            nombre_fase(v.fase),
                            v.participantes.len(),
                            v.bloqueados.len(),
                            nombres,
                            rutas.join(","),
                            pings.join(",")
                        );
                        continue;
                    }
                    match l {
                        "salir" => {
                            salir_pedido = true;
                            core.enviar(CoreCmd::SalirDeSala);
                        }
                        "cerrar" if es_host => {
                            salir_pedido = true;
                            core.enviar(CoreCmd::SalirDeSala);
                        }
                        "unirse" if !es_host => {
                            if let Some((nombre, codigo, pin, relay)) = datos_union.clone() {
                                salir_pedido = false;
                                println!("REINTENTO");
                                core.enviar(CoreCmd::UnirseSala {
                                    nombre,
                                    codigo,
                                    pin,
                                    forzar_relay: relay,
                                });
                            }
                        }
                        otra if es_host => {
                            let mut p = otra.split_whitespace();
                            match (p.next(), p.next()) {
                                (Some("expulsar"), Some(id)) => {
                                    if let Ok(id) = id.parse() {
                                        core.enviar(CoreCmd::Expulsar { id });
                                    }
                                }
                                (Some("bloquear"), Some(id)) => {
                                    if let Ok(id) = id.parse() {
                                        core.enviar(CoreCmd::Bloquear { id });
                                    }
                                }
                                (Some("desbloquear"), Some(sid)) => {
                                    if let Ok(sid) = sid.parse() {
                                        core.enviar(CoreCmd::Desbloquear { steam_id: sid });
                                    }
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    core.enviar(CoreCmd::Apagar);
                    std::thread::sleep(Duration::from_millis(300));
                    return 0;
                }
            }
        }

        let vista = lock(&core.view).clone();
        seg.actualizar(&vista);
        if vista.fase != Fase::Lobby {
            intento_iniciado = true;
        }

        let en_lobby = vista.fase == Fase::Lobby && vista.rol.is_none();
        let terminar = (salir_pedido && en_lobby && seg.aviso_actual.is_some())
            || (salir_al_rechazo
                && !es_host
                && intento_iniciado
                && en_lobby
                && seg.aviso_actual.is_some());
        if terminar {
            std::thread::sleep(Duration::from_millis(200));
            core.enviar(CoreCmd::Apagar);
            std::thread::sleep(Duration::from_millis(300));
            return 0;
        }

        std::thread::sleep(Duration::from_millis(40));
    }
}

// ============================================================================
// Suite orquestadora
// ============================================================================

struct Hijo {
    nombre: String,
    proceso: Child,
    entrada: Option<std::process::ChildStdin>,
    lineas: Receiver<String>,
    recibidas: Vec<String>,
}

impl Hijo {
    fn lanzar(nombre: &str, args: &[&str]) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: los hijos no abren consola propia.
            cmd.creation_flags(0x0800_0000);
        }
        let mut proceso = cmd.spawn().map_err(|e| e.to_string())?;
        let entrada = proceso.stdin.take();
        let salida = proceso.stdout.take().ok_or("sin stdout")?;
        let errores = proceso.stderr.take().ok_or("sin stderr")?;
        let (tx, rx): (Sender<String>, Receiver<String>) = channel();

        let tx_out = tx.clone();
        std::thread::spawn(move || {
            let lector = std::io::BufReader::new(salida);
            for linea in lector.lines().map_while(Result::ok) {
                if tx_out.send(linea).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let lector = std::io::BufReader::new(errores);
            for linea in lector.lines().map_while(Result::ok) {
                let _ = tx.send(format!("STDERR {linea}"));
            }
        });

        Ok(Self {
            nombre: nombre.to_string(),
            proceso,
            entrada,
            lineas: rx,
            recibidas: Vec::new(),
        })
    }

    fn enviar(&mut self, orden: &str) {
        if let Some(entrada) = self.entrada.as_mut() {
            let _ = writeln!(entrada, "{orden}");
            let _ = entrada.flush();
        }
        println!("  -> [{}] {orden}", self.nombre);
    }

    fn esperar<F: Fn(&str) -> bool>(
        &mut self,
        descripcion: &str,
        timeout: Duration,
        predicado: F,
    ) -> Result<String, String> {
        let inicio = Instant::now();
        loop {
            let restante = timeout.saturating_sub(inicio.elapsed());
            if restante.is_zero() {
                return Err(format!(
                    "tiempo agotado esperando «{descripcion}» en {}",
                    self.nombre
                ));
            }
            match self
                .lineas
                .recv_timeout(restante.min(Duration::from_millis(1500)))
            {
                Ok(linea) => {
                    println!("  [{}] {}", self.nombre, linea);
                    self.recibidas.push(linea.clone());
                    if predicado(&linea) {
                        return Ok(linea);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.proceso.try_wait().ok().flatten().is_some() {
                        while let Ok(linea) = self.lineas.try_recv() {
                            println!("  [{}] {}", self.nombre, linea);
                            if predicado(&linea) {
                                return Ok(linea);
                            }
                        }
                        return Err(format!(
                            "{} terminó antes de tiempo esperando «{descripcion}»",
                            self.nombre
                        ));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!(
                        "{} cerró la salida esperando «{descripcion}»",
                        self.nombre
                    ));
                }
            }
        }
    }

    fn esperar_prefijo(&mut self, prefijo: &str, timeout: Duration) -> Result<String, String> {
        let p = prefijo.to_string();
        self.esperar(prefijo, timeout, move |l| l.starts_with(&p))
    }

    fn esperar_contiene(&mut self, fragmento: &str, timeout: Duration) -> Result<String, String> {
        let f = fragmento.to_string();
        self.esperar(fragmento, timeout, move |l| l.contains(&f))
    }

    fn steam_id(&self) -> Option<u64> {
        self.recibidas
            .iter()
            .find_map(|l| l.strip_prefix("LISTO Steam "))
            .and_then(|resto| resto.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
    }
}

impl Drop for Hijo {
    fn drop(&mut self) {
        let _ = self.proceso.kill();
        let _ = self.proceso.wait();
    }
}

fn parse_identidad(linea: &str) -> (u32, u32) {
    let mut id = 0;
    let mut host = 0;
    for parte in linea.split_whitespace() {
        if let Some(v) = parte.strip_prefix("id=") {
            id = v.parse().unwrap_or(0);
        }
        if let Some(v) = parte.strip_prefix("host=") {
            host = v.parse().unwrap_or(0);
        }
    }
    (id, host)
}

fn tiene_ping(linea: &str, id: u32) -> bool {
    let prefijo = format!("{id}:");
    linea
        .split_whitespace()
        .nth(1)
        .is_some_and(|lista| lista.split(',').any(|t| t.starts_with(&prefijo)))
}

macro_rules! comprobar {
    ($ok:ident, $fallos:ident, $nombre:expr, $cond:expr) => {
        if $cond {
            $ok += 1;
            println!("PASS {}", $nombre);
        } else {
            $fallos += 1;
            println!("FAIL {}", $nombre);
        }
    };
}

macro_rules! intentar {
    ($ok:ident, $fallos:ident, $res:expr) => {
        match $res {
            Ok(v) => {
                $ok += 1;
                println!("PASS {}", v.trim());
                v
            }
            Err(e) => {
                $fallos += 1;
                println!("FAIL {e}");
                String::new()
            }
        }
    };
}

fn suite() -> i32 {
    println!("== VozLink · suite de extremo a extremo por Steam (AppID 480) ==");
    let mut ok = 0u32;
    let mut fallos = 0u32;

    // --- 1. Anfitrión --------------------------------------------------------
    let mut host = match Hijo::lanzar(
        "host",
        &[
            "host",
            "--nick",
            "Anfitrión",
            "--sala",
            "Prueba E2E",
            "--pin",
            "4321",
        ],
    ) {
        Ok(h) => h,
        Err(e) => {
            println!("FAIL no se pudo lanzar el anfitrión: {e}");
            return 1;
        }
    };
    let linea_listo = match host.esperar_prefijo("LISTO Steam", Duration::from_secs(75)) {
        Ok(l) => l,
        Err(e) => {
            println!("FAIL {e}");
            return 1;
        }
    };
    let mut campos = linea_listo.split_whitespace();
    let _ = campos.next();
    let _ = campos.next();
    let codigo_sala = campos.next().unwrap_or("").to_string();
    comprobar!(
        ok,
        fallos,
        "el anfitrión obtiene un código anónimo de Steam",
        codigo_sala.starts_with("VZ-")
    );
    let _ = host.esperar_prefijo("FASE EnSala", Duration::from_secs(10));
    let _ = host.esperar_prefijo("ROSTER 1 ", Duration::from_secs(10));
    println!("-- código de sala: {codigo_sala}");

    // --- 2. PIN incorrecto ---------------------------------------------------
    {
        let mut intruso = match Hijo::lanzar(
            "intruso",
            &[
                "guest",
                "--nick",
                "Intruso",
                "--codigo",
                &codigo_sala,
                "--pin",
                "0000",
                "--salir-al-rechazo",
            ],
        ) {
            Ok(h) => h,
            Err(e) => {
                println!("FAIL no se pudo lanzar al intruso: {e}");
                fallos += 1;
                return if fallos == 0 { 0 } else { 1 };
            }
        };
        match intruso.esperar_contiene("PIN incorrecto", Duration::from_secs(75)) {
            Ok(_) => {
                ok += 1;
                println!("PASS PIN incorrecto rechazado con aviso claro");
            }
            Err(e) => {
                fallos += 1;
                println!("FAIL {e}");
            }
        }
        match intruso.esperar_prefijo("FASE Lobby", Duration::from_secs(10)) {
            Ok(_) => {
                ok += 1;
                println!("PASS el intruso vuelve al lobby");
            }
            Err(e) => {
                fallos += 1;
                println!("FAIL {e}");
            }
        }
    }

    // --- 3. Dos invitados (Ana directa, Beto forzando relay) ----------------
    let mut ana = match Hijo::lanzar(
        "ana",
        &[
            "guest",
            "--nick",
            "Ana",
            "--codigo",
            &codigo_sala,
            "--pin",
            "4321",
        ],
    ) {
        Ok(h) => h,
        Err(e) => {
            println!("FAIL no se pudo lanzar a Ana: {e}");
            return 1;
        }
    };
    let mut beto = match Hijo::lanzar(
        "beto",
        &[
            "guest",
            "--nick",
            "Beto",
            "--codigo",
            &codigo_sala,
            "--pin",
            "4321",
            "--relay",
        ],
    ) {
        Ok(h) => h,
        Err(e) => {
            println!("FAIL no se pudo lanzar a Beto: {e}");
            return 1;
        }
    };

    let ident_ana = intentar!(
        ok,
        fallos,
        ana.esperar_prefijo("IDENTIDAD", Duration::from_secs(60))
    );
    let (id_ana, host_ana) = parse_identidad(&ident_ana);
    comprobar!(
        ok,
        fallos,
        "Ana entra en la sala con id de invitado y host 1",
        id_ana >= 2 && host_ana == 1
    );
    let ident_beto = intentar!(
        ok,
        fallos,
        beto.esperar_prefijo("IDENTIDAD", Duration::from_secs(60))
    );
    let (id_beto, host_beto) = parse_identidad(&ident_beto);
    comprobar!(
        ok,
        fallos,
        "Beto entra en la sala con id de invitado distinto",
        id_beto >= 2 && id_beto != id_ana && host_beto == 1
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión ve a los tres participantes",
        host.esperar("ROSTER 3", Duration::from_secs(20), |l| l
            .starts_with("ROSTER 3 "))
            .is_ok()
    );
    let roster_linea = host.recibidas.last().cloned().unwrap_or_default();
    comprobar!(
        ok,
        fallos,
        "el roster del anfitrión incluye a Ana, Beto y al propio anfitrión",
        roster_linea.contains(":Anfitrión:")
            && roster_linea.contains(":Ana:")
            && roster_linea.contains(":Beto:")
    );

    // --- 4. RTT de aplicación y telemetría de ruta ----------------------------
    let pings_host = host.esperar(
        "PINGS de Ana y Beto en el anfitrión",
        Duration::from_secs(40),
        |l| l.starts_with("PINGS ") && tiene_ping(l, id_ana) && tiene_ping(l, id_beto),
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión mide RTT de aplicación con ambos invitados",
        pings_host.is_ok()
    );
    let pings_ana = ana.esperar(
        "PINGS del anfitrión en Ana",
        Duration::from_secs(40),
        |l| l.starts_with("PINGS ") && tiene_ping(l, 1),
    );
    comprobar!(
        ok,
        fallos,
        "Ana mide RTT de aplicación con el anfitrión",
        pings_ana.is_ok()
    );
    let pings_beto = beto.esperar(
        "PINGS del anfitrión en Beto",
        Duration::from_secs(40),
        |l| l.starts_with("PINGS ") && tiene_ping(l, 1),
    );
    comprobar!(
        ok,
        fallos,
        "Beto mide RTT de aplicación con el anfitrión",
        pings_beto.is_ok()
    );
    host.enviar("estado");
    let telemetria = match host.esperar_prefijo("AHORA ", Duration::from_secs(5)) {
        Ok(l) => l,
        Err(e) => {
            println!("FAIL {e}");
            fallos += 1;
            String::new()
        }
    };
    let rutas_host = telemetria
        .split_whitespace()
        .find_map(|p| p.strip_prefix("rutas="))
        .unwrap_or("");
    comprobar!(
        ok,
        fallos,
        "Beto entra por relay SDR al forzar la ruta",
        rutas_host
            .split(',')
            .any(|t| t.starts_with(&format!("{id_beto}:relay/")))
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión conoce la ruta y el puerto virtual de Ana",
        rutas_host.split(',').any(|t| {
            t.starts_with(&format!("{id_ana}:relay/"))
                || t.starts_with(&format!("{id_ana}:directo/"))
        })
    );

    // --- 5. Expulsión de Ana --------------------------------------------------
    host.enviar(&format!("expulsar {id_ana}"));
    let aviso_expulsion = ana.esperar("aviso de expulsión en Ana", Duration::from_secs(15), |l| {
        l.starts_with("AVISO ") && l.contains("expulsaron")
    });
    comprobar!(
        ok,
        fallos,
        "Ana recibe el aviso de expulsión",
        aviso_expulsion.is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "Ana vuelve al lobby tras la expulsión",
        ana.esperar_prefijo("FASE Lobby", Duration::from_secs(10))
            .is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión se queda con dos participantes tras expulsar a Ana",
        host.esperar("ROSTER 2", Duration::from_secs(10), |l| l
            .starts_with("ROSTER 2 "))
            .is_ok()
    );
    drop(ana);

    // --- 6. Ana vuelve a entrar ----------------------------------------------
    let mut ana = match Hijo::lanzar(
        "ana2",
        &[
            "guest",
            "--nick",
            "Ana",
            "--codigo",
            &codigo_sala,
            "--pin",
            "4321",
        ],
    ) {
        Ok(h) => h,
        Err(e) => {
            println!("FAIL no se pudo relanzar a Ana: {e}");
            return 1;
        }
    };
    let ident_ana2 = intentar!(
        ok,
        fallos,
        ana.esperar_prefijo("IDENTIDAD", Duration::from_secs(60))
    );
    let (id_ana2, _) = parse_identidad(&ident_ana2);
    // El SteamID anónimo es de este proceso (ana2), no el de la primera Ana.
    let steam_id_ana = ana.steam_id().unwrap_or(0);
    comprobar!(
        ok,
        fallos,
        "Ana puede volver a entrar tras ser expulsada",
        id_ana2 >= 2 && id_ana2 != id_ana
    );
    let _ = host.esperar("ROSTER 3", Duration::from_secs(15), |l| {
        l.starts_with("ROSTER 3 ")
    });

    // --- 7. Bloqueo de Ana ----------------------------------------------------
    host.enviar(&format!("bloquear {id_ana2}"));
    let aviso_bloqueo = ana.esperar("aviso de bloqueo en Ana", Duration::from_secs(15), |l| {
        l.starts_with("AVISO ") && l.contains("bloqueado")
    });
    comprobar!(
        ok,
        fallos,
        "Ana recibe el aviso de bloqueo",
        aviso_bloqueo.is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "Ana vuelve al lobby tras el bloqueo",
        ana.esperar_prefijo("FASE Lobby", Duration::from_secs(10))
            .is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión registra el bloqueo y se queda con dos participantes",
        host.esperar("ROSTER 2 tras bloqueo", Duration::from_secs(10), |l| {
            l.starts_with("ROSTER 2 ")
        })
        .is_ok()
            && host
                .esperar_prefijo("BLOQUEADOS 1", Duration::from_secs(10))
                .is_ok()
    );
    // Se conserva el proceso de Ana para que reintente con el mismo SteamID.

    // --- 8. La misma Ana (mismo SteamID anónimo) reintenta --------------------
    // Un proceso nuevo tendría otro SteamID anónimo; el bloqueo es por SteamID,
    // así que el reintento tiene que salir del mismo proceso.
    let lineas_antes = ana.recibidas.len();
    ana.enviar("unirse");
    let reintento = ana.esperar_prefijo("FASE Lobby", Duration::from_secs(40));
    comprobar!(
        ok,
        fallos,
        "la persona bloqueada, desde el mismo proceso, no consigue entrar",
        reintento.is_ok()
    );
    let ultimo_aviso = ana
        .recibidas
        .iter()
        .skip(lineas_antes)
        .rev()
        .find(|l| l.starts_with("AVISO "))
        .cloned()
        .unwrap_or_default();
    comprobar!(
        ok,
        fallos,
        "el reintento bloqueado deja un aviso en la interfaz",
        !ultimo_aviso.is_empty() && !ultimo_aviso.contains("Conectando")
    );
    println!("   (aviso que ve la persona bloqueada: {ultimo_aviso})");

    // El anfitrión no debe haber cambiado de roster por el intento bloqueado.
    host.enviar("estado");
    let ahora = match host.esperar_prefijo("AHORA ", Duration::from_secs(5)) {
        Ok(l) => l,
        Err(e) => {
            println!("FAIL {e}");
            fallos += 1;
            String::new()
        }
    };
    comprobar!(
        ok,
        fallos,
        "el anfitrión mantiene dos participantes y un bloqueo tras el intento",
        ahora.contains("fase=EnSala")
            && ahora.contains("roster=2")
            && ahora.contains("bloqueados=1")
            && !ahora.contains("Ana")
    );

    // --- 9. Desbloqueo y nueva entrada ---------------------------------------
    if steam_id_ana != 0 {
        host.enviar(&format!("desbloquear {steam_id_ana}"));
        comprobar!(
            ok,
            fallos,
            "el anfitrión desbloquea a Ana",
            host.esperar_prefijo("BLOQUEADOS 0", Duration::from_secs(10))
                .is_ok()
        );
    }
    ana.enviar("unirse");
    let ident_ana3 = intentar!(
        ok,
        fallos,
        ana.esperar_prefijo("IDENTIDAD", Duration::from_secs(60))
    );
    let (id_ana3, _) = parse_identidad(&ident_ana3);
    comprobar!(
        ok,
        fallos,
        "Ana vuelve a entrar tras el desbloqueo",
        id_ana3 >= 2
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión vuelve a ver tres participantes",
        host.esperar("ROSTER 3", Duration::from_secs(15), |l| l
            .starts_with("ROSTER 3 "))
            .is_ok()
    );

    // --- 10. Salida voluntaria (BYE) ------------------------------------------
    ana.enviar("salir");
    let aviso_salida = ana.esperar("aviso de salida en Ana", Duration::from_secs(10), |l| {
        l.starts_with("AVISO ") && l.contains("Saliste")
    });
    comprobar!(
        ok,
        fallos,
        "Ana recibe confirmación al salir",
        aviso_salida.is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión procesa el BYE y se queda con dos participantes",
        host.esperar("ROSTER 2 tras BYE", Duration::from_secs(15), |l| {
            l.starts_with("ROSTER 2 ")
        })
        .is_ok()
    );
    drop(ana);

    // --- 11. Cierre de la sala ------------------------------------------------
    host.enviar("cerrar");
    let aviso_cierre = beto.esperar("aviso de cierre en Beto", Duration::from_secs(15), |l| {
        l.starts_with("AVISO ") && l.contains("cerró la sala")
    });
    comprobar!(
        ok,
        fallos,
        "Beto recibe el aviso de que la sala se cerró",
        aviso_cierre.is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "Beto vuelve al lobby al cerrarse la sala",
        beto.esperar_prefijo("FASE Lobby", Duration::from_secs(10))
            .is_ok()
    );
    comprobar!(
        ok,
        fallos,
        "el anfitrión vuelve al lobby al cerrar la sala",
        host.esperar_prefijo("FASE Lobby", Duration::from_secs(10))
            .is_ok()
    );

    drop(host);
    drop(beto);

    println!("== Resultado: {ok} PASS, {fallos} FAIL ==");
    if fallos == 0 {
        0
    } else {
        1
    }
}
