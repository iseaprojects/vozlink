# Traspaso a otro agente — VozLink

**Fecha:** 2026-12-15 (America/Caracas)
**Repo:** `C:\Users\gigaw\projects\vozlink`
**Remoto:** `https://github.com/iseaprojects/vozlink` · rama `main`
**Punto de partida:** commit `32832be` («README renovado con logotipo, captura y badges; LICENSE MIT; ZIP de release en empaquetar.ps1»), etiqueta `v0.1.0`.
**Estado:** integrado y subido a `origin/main` en el commit `4f0db53` (y los commits posteriores que actualizan este documento y la versión). CI verde: run `49530299075` y el del commit de documentación. Se publica como **release `v0.1.1`** con el ZIP `VozLink-0.1.1-win64.zip`. `git log -1 --stat` muestra el último commit.

Este documento es para el siguiente agente: qué se cambió, cómo se verificó, dónde está cada pieza y qué queda pendiente. Los cambios de la revisión inicial (turno 1) estaban sin commitear y se incluyen aquí junto con la refactorización, las pruebas, el audio en tiempo real, la UI y la CI (turno 2).

---

## 0. Resumen ejecutivo

A partir de la petición «revisa qué tal está el proyecto y si se puede mejorar», se hizo:

1. **Revisión** con arreglos de bajo riesgo en el audio, el núcleo y la documentación.
2. **Refactorización** del núcleo en una máquina de estados pura (`EstadoSala`) y un envoltorio de hilos (`Nucleo`).
3. **28 pruebas nuevas del núcleo** con una red falsa en memoria, sin Steam ni hardware.
4. **Audio en tiempo real**: el callback de salida es dueño del mezclador, sin locks en el camino de salida; captura y salida usan anillos SPSC; mezclador con ranuras fijas preasignadas.
5. **UI**: preferencias persistentes, confirmaciones antes de acciones destructivas, diseño adaptable y corrección del badge «Con PIN» de los invitados. Módulos `gui/` separados.
6. **CI** en GitHub Actions para `windows-latest` (formato, Clippy, pruebas y build release).
7. **Verificación**: 59 pruebas pasan, Clippy estricto limpio, formato limpio, suite E2E real por Steam 34 PASS / 0 FAIL, release y ZIP regenerados.

---

## 1. Cambios de la revisión inicial (turno 1)

Estaban en el *working tree* sin commit y quedan incluidos en este commit.

- **Paquetes de audio duplicados/atrasados (`src/audio.rs`)**: antes un paquete atrasado reescribía la secuencia y el siguiente paquete se interpretaba como hueco, generando PLC/FEC falsos y audio fuera de tiempo. Se añadió `Secuencia { ultimo, cuando }`:
  - duplicado (`salto == 0`) → se descarta;
  - paquete viejo si el último aceptado llegó hace menos de 1 s (`VENTANA_REORDEN`) → se descarta sin tocar la secuencia;
  - huecos de 2 a 4 tramas → se ocultan con FEC/PLC (hasta 3 perdidas, `MAX_HUECO_OCULTABLE`);
  - salto grande tras parón largo → se acepta como resincronización.
  - Prueba: `duplicados_y_paquetes_atrasados_no_ensucian_la_secuencia`.
- **Volúmenes huérfanos**: `ResetPlayback` limpia también `volumes` y `peer_volumes`; `SetRoster` recorta ambos. Antes el volumen por persona podía quedar visible en la UI pero no aplicarse.
- **Tope de conexiones pendientes**: `MAX_PENDIENTES = 64` en `EstadoSala` (antes en `Nucleo`). Al llegar una conexión más sin `HELLO`, se desconecta.
- **Documentación**: README/LEEME ya no dicen que haga falta Steam instalado/abierto para usar el ZIP; el contador de pruebas se actualizó.
- El `Vec` reutilizado para IDs en `Mixer` del turno 1 fue **reemplazado** en el turno 2 por ranuras fijas preasignadas.

---

## 2. Estructura nueva del núcleo (`src/core/`)

| Archivo | Responsabilidad |
| --- | --- |
| `src/core/mod.rs` | Documentación, constantes (`TICK`, `JOIN_TIMEOUT`, `HANDSHAKE_TIMEOUT`, `PENDING_TIMEOUT`, `PING_INTERVAL`, `NOTICE_TTL`, `REFRESH_INTERVAL`, `MAX_LOG`, `MAX_LOTE`, `MAX_PENDIENTES`) y re-exportaciones públicas (`AppView`, `Aviso`, `CoreCmd`, `EnlaceVista`, `Fase`, `LineaRegistro`, `Nivel`, `ParticipanteVista`, `Rol`, `SteamUi`, `spawn`, `CoreHandle`, `limpiar_nombre`). |
| `src/core/modelo.rs` | `AppView` (con `inicial()` ahora `pub(crate)`), `CoreCmd`, `SteamUi`, `Fase`, `Rol`, `Nivel`, `LineaRegistro`, `Aviso`, `EnlaceVista`, `ParticipanteVista`. Datos puros, sin hilos. |
| `src/core/estado.rs` | `EstadoSala`: toda la lógica de sala/roster/moderación/timeouts/PING-PONG. Antes era `Nucleo` dentro de `core.rs`. |
| `src/core/nucleo.rs` | `Nucleo`: hilo envoltorio con los canales `cmd_rx`, `audio_rx`, `steam_rx`, el `egui::Context`, la vista compartida y el bucle de 10 ms. `CoreHandle` y `spawn` viven aquí. |
| `src/core/texto.rs` | `limpiar_nombre`, `limpiar_sala`, `limpiar_pin`, `motivo_recortado`, `describir_ruta` y sus 3 pruebas. |
| `src/core/estado/pruebas.rs` | 28 pruebas deterministas de la máquina de estados con `RedFalsa`. |

**Cómo funciona ahora `EstadoSala`:**

- No tiene canales ni hilos: recibe eventos ya normalizados y **acumula efectos** en `steam_cmd: Vec<SteamCmd>` y `audio_cmd: Vec<AudioCmd>`.
- Métodos de entrada: `procesar_steam(SteamEvent)`, `procesar_audio(AudioEvent)`, `procesar_cmd(CoreCmd)` y `tick(ahora: Instant)`.
- El envoltorio drena efectos con `tomar_steam()` / `tomar_audio()` y los reenvía al hilo de Steam o al de audio (`Nucleo::volcar_efectos`).
- El reloj se inyecta en `tick(ahora)`; las comparaciones de timeout usan `ahora.duration_since(desde)` (no `Instant::now()` dentro de la máquina de estados). Esto permite probar timeouts sin dormir.
- `apagar()` indica al envoltorio que debe terminar. `marcar_entorno_no_listo(texto)` sustituye la escritura directa de `steam_ui` desde el hilo.
- El registro y el aviso viven en `EstadoSala` (`registro`, `aviso`, `aviso_hasta`); `vista(&AudioShared, &HashSet<u32>, descartes)` construye el `AppView` que el envoltorio copia a la vista compartida. `Nucleo` mantiene `sucio` y `ultima_publicacion` y publica cada ~80 ms o cuando procesa eventos.
- `Nucleo::ejecutar` hace el bootstrap de Steam (`prepare_environment`), crea los canales de Steam, drena `cmd_rx`/`audio_rx`/`steam_rx` y llama a `EstadoSala::tick` en cada vuelta.
- Se añadió el campo `sala_con_pin: bool` en `EstadoSala` para corregir un bug de UI: **el invitado no veía el badge «Con PIN»** porque su `pin_sala` se limpiaba al unirse. Ahora el invitado lo deduce de `pin_intento` no vacío al recibir `WELCOME`; el anfitrión lo fija al crear la sala. `vista()` usa ese campo.

---

## 3. Pruebas del núcleo

Archivo: `src/core/estado/pruebas.rs` (hijo de `estado`, declarado con `#[cfg(test)] mod pruebas;` al final de `estado.rs`).

**Arnés `RedFalsa`:**

- `NodoRed { steam_id, estado: EstadoSala, audio: Vec<AudioCmd> }`; `RedFalsa` guarda nodos, enlaces y una cola `VecDeque<(u64, SteamEvent)>`.
- `agregar(id)` crea el estado y le entrega `SteamEvent::LoggedOn`.
- Traduce `SteamCmd`: `Connect` → `PeerConnected` en ambos nodos (con `relay`/`vport`); `Send` → `SteamEvent::Message` sólo si hay enlace; `DisconnectPeer` → `PeerDisconnected` al remoto (no al local); `CloseAll` → cierra enlaces y avisa a los remotos; `Shutdown` se registra en `apagados`.
- `procesar_todo()` entrega eventos hasta que la cola queda vacía (con tope anti-bucles).
- `tick(idx, ahora)` pasa el reloj explícitamente; `mandar(idx, CoreCmd)` procesa comandos; `aviso(idx)`/`participa(...)`/`mi_id(...)` son ayudas de aserción.

**Cobertura (28 pruebas):** estado inicial/lobby; crear sala (anfitrión, roster inicial, órdenes de audio); sin Steam listo no se crea; unión de invitado y roster espejo; PIN incorrecto; código inválido; sala llena rechaza al invitado 17; expulsión; bloqueo y reintento fallido; desbloqueo y reentrada; salida voluntaria (`BYE`); cierre de sala (`ROOM_CLOSED`); sincronización silencio/sordera; reenvío de audio entre invitados con remitente falsificado reescrito; audio de invitado silenciado no se reenvía; PING/PONG mide RTT en ambos sentidos; timeout de unión; timeout de saludo (`HELLO` sin `WELCOME`); conexiones pendientes vencen y están limitadas; versión incompatible se rechaza y desconecta; paquete corrupto no rompe la sala; `Apagar` avisa y envía `Shutdown`; reconexión libera el id anterior; roster sin mi id expulsa al invitado; descartar aviso/limpiar registro; aviso caduca con el reloj inyectado; apagado no emite pings; vista inicial y vista con roster/código/silencio propio.

**Distribución actual de las 59 pruebas de librería:**

| Módulo | Pruebas |
| --- | --- |
| `core` (28 de estado + 3 de texto) | 31 |
| `audio` | 9 |
| `protocol` | 6 |
| `gui` (3 de estilos + 2 de preferencias) | 5 |
| `code` | 4 |
| `steam` | 2 |
| `steam_bootstrap` | 2 |
| **Total** | **59** |

El binario `vozlink-probe` y `main` no tienen pruebas unitarias propias (la suite E2E es la sonda).

Cómo ejecutarlas:

```powershell
cargo test --all-targets
cargo test --lib core::          # sólo el núcleo
```

---

## 4. Audio en tiempo real (`src/audio.rs`)

**Dependencia nueva:** `ringbuf = "0.6"` (anillos SPSC lock-free).

### Salida (callback de audio)

- `PlaybackEngine` es dueño de `mixer: Mixer`, `ordenes: HeapCons<RenderCmd>`, `descartes: Arc<AtomicU64>`, `ultimos_descartes`, `rate`, `channels`, `inter` (remuestreador) y `mono_out` reutilizado.
- `RenderCmd` (enum `Copy`, con `#[allow(clippy::large_enum_variant)]` porque la trama PCM va inline para no asignar): `Frame { sender, pcm: [f32; FRAME_SAMPLES] }`, `SetVolume`, `SetMaster`, `SetDeafened`, `Retain { ids: [u32; MAX_PARTICIPANTS], len }`, `Reset`.
- El anillo se crea en `Control::intentar_abrir_salida` con `HeapRb::<RenderCmd>::new(RENDER_QUEUE)` (`RENDER_QUEUE = 256`, ~1 MiB). El `HeapProd` se guarda en `Control::render`; el `HeapCons` se mueve al callback.
- `PlaybackEngine::fill` llama a `atender_ordenes()` (drena el anillo con `try_pop`) y luego mezcla. Nunca toma un mutex del mezclador.
- `Mixer` ya no usa `HashMap` ni `VecDeque<Vec<f32>>`: tiene `slots: Vec<PeerMix>` de tamaño fijo `MAX_PARTICIPANTS` (16). Cada `PeerMix` tiene `id: Option<u32>`, `frames: VecDeque<[f32; FRAME_SAMPLES]>` con capacidad `MAX_BUFFER_FRAMES + 1` reservada en `Mixer::new`, `buffer_started`, `volume`. `clear_streams()` y `retain_ids(&[u32])` liberan ranuras sin desasignar; `mix_next` recorre las ranuras.
- `buffer_drops` sigue siendo un `u64` dentro de `Mixer`; `PlaybackEngine::aplicar(Frame)` calcula el delta y lo suma al atómico `descartes`. `AudioHandle::buffer_drops()` lee el atómico.
- `AudioHandle` ahora guarda `cmd_tx`, `shared`, `hablantes: Arc<Mutex<HashMap<u32, Instant>>>` y `descartes: Arc<AtomicU64>`. `active_speakers()` usa `hablantes_activos(&mapa, Instant::now())` (`SPEAKING_HOLD = 300 ms`); ya no consulta el mezclador.
- `Control::enviar_render(cmd)` hace `try_push` y descarta si el anillo está lleno (preferible a bloquear o acumular latencia).
- `Control::intentar_abrir_salida` construye el `Mixer` nuevo desde `AudioShared` (`master_volume`, `deafened`, `peer_volumes`) antes de crear el stream; tras `play()` guarda el productor. `abrir_salida` pone `render = None` y `output_stream = None` al empezar.
- `SetMasterVolume` ahora hace `clamp(0.0, VOLUME_MAX)` (1.5): antes el slider permitía 150 % pero el hilo de audio lo limitaba a 1.0.
- `SetInputDevice` / `SetOutputDevice` ahora llaman a `refrescar_dispositivos()` antes de reabrir, de modo que una selección guardada que ya no exista cae al dispositivo predeterminado en vez de dejar un error.

### Decodificación

- `decodificar_paquete(decoder, secuencia, seq, data, emitir: &mut dyn FnMut([f32; FRAME_SAMPLES])) -> (u64, u64)` ya no conoce el mezclador: entrega cada trama PCM por el callback `emitir`. Si `n < FRAME_SAMPLES`, rellena con ceros el resto.
- `ingestar(...)` recibe `inbound`, `shared`, `hablantes`, `render: &mut Option<HeapProd<RenderCmd>>`, `sender`, `seq`, `voice`, `data`; empuja `RenderCmd::Frame` con `try_push`. Marca al hablante en `hablantes` sólo si se emitió alguna trama; si `voice == false` o datos vacíos limpia la secuencia y quita al hablante.
- Estadísticas (`rx_voice_frames`, `plc_frames`, `decode_errors`) siguen en `AudioShared`.

### Captura

- `CAPTURE_RING = 48_000` muestras (`HeapRb::<f32>`). En `construir_entrada<T>` el callback hace la media de canales a mono y `tx.try_push(muestra)` por muestra; si el anillo está lleno incrementa `input_drops` (`AtomicU64`). No clona un `Vec` por bloque.
- Para despertar al hilo de captura se usa un `sync_channel::<()>(1)`: el callback hace `aviso_tx.try_send(())`; `hilo_captura(rx: HeapCons<f32>, avisos: Receiver<()>, tasa_dispositivo, shared, evt_tx)` se bloquea en `recv_timeout(20 ms)`, drena el anillo con `pop_slice(&mut [f32; 512])`, remuestrea si hace falta, acumula y llama a `Captura::procesar` por cada 960 muestras. Si el emisor de avisos se desconecta (stream cerrado), drena una última vez y termina.
- La doc de cabecera de `audio.rs` se actualizó para describir esta arquitectura.

### Pruebas de audio (9)

- Se actualizaron las pruebas existentes al nuevo `Mixer`/`PlaybackEngine`: `mezclador_suma_con_volumen_y_sin_audio_da_silencio`, `mezclador_descarta_lo_mas_viejo_y_respeta_el_roster`, `interpolador_a_44k_no_se_cuelga_y_da_la_mitad`, `captura_silencia_no_emite_y_con_voz_codifica`, `opus_ida_y_vuelta_con_perdida_usa_fec_o_plc`, `duplicados_y_paquetes_atrasados_no_ensucian_la_secuencia`.
- Nuevas: `hablantes_activos_caducan` y `el_motor_de_salida_aplica_ordenes_del_anillo_sin_locks` (empuja `RenderCmd::Frame`/`SetMaster`/`Retain` por el anillo, comprueba salida, silencio y descartes atómicos).
- `Mixer::frames_de(id)` y `PlaybackEngine::de_prueba(...)` son ayudas `#[cfg(test)]`.

### Límites conocidos del audio RT (para el siguiente agente)

- El callback de salida no toma locks del mezclador, pero `PlaybackEngine::render_mono` en modo remuestreo usa `Interpolador.salida: VecDeque<f32>`, que puede reasignar si crece; `mono_out` está preasignado con capacidad 8192 y también podría crecer con callbacks muy grandes. No hay benchmark/medición de deadlines.
- El callback de **captura** todavía hace `aviso_tx.try_send(())` sobre un `sync_channel` estándar (que internamente usa un mutex) para despertar al hilo de captura. Si se busca RT estricto, sustituir el aviso por otro mecanismo.
- Los callbacks de error de cpal hacen `err_shared.lock()` al recibir un error (raro).
- No se probó acústicamente con micrófono/altavoces reales; la suite E2E sí arranca el hilo de audio real y pasó.

---

## 5. Interfaz (`src/gui/`)

| Archivo | Contenido |
| --- | --- |
| `src/gui/mod.rs` | `VozLinkApp`, `Confirmacion`, `Preferencias`, `VozLinkApp::new(cc: &eframe::CreationContext)`, `apodo_efectivo`, `copiar`, `boton_copiar`, `Drop`; declaración de módulos y re-export de `aplicar_estilos`. |
| `src/gui/estilos.rs` | Paleta oscura, estilos, `fuerte`, `mono`, `paleta`, `aplicar_estilos`, `titulo_oscuro`, tarjetas, botones, insignias, avatar, medidor, `recortar`, `color_avatar`, `iniciales`, `hay_error` (sólo test) y las 3 pruebas de estilos. |
| `src/gui/vistas.rs` | Todos los métodos de vista (`cabecera`, `banner_aviso`, `vista_lobby`, `tarjeta_*`, `vista_sala`, `fila_participante`, `tarjeta_conexion`, `tarjeta_sesion`, `tarjeta_bloqueados`, `barra_control`, `panel_registro`, `mostrar_confirmacion`), `texto_telemetria`, `tarjeta_consejos` y la `impl eframe::App for VozLinkApp` (incluye `save`, `clear_color`, `ui`). |

Cambios funcionales de UI:

- **Persistencia**: `Cargo.toml` activa `eframe` con `features = ["persistence"]` y añade `serde` con `derive`. Clave eframe `"vozlink-preferencias"`. `Preferencias` guarda: `apodo`, `sala_nombre`, `forzar_relay`, `mostrar_registro`, `volumen_general` (fracción 0–1.5), `ganancia_micro_db`, `puerta_ruido_db`, `microfono: Option<String>`, `altavoz: Option<String>`. `Default` tiene `mostrar_registro = true`. En `new(cc)` se leen con `eframe::get_value`, se validan (`is_finite`, clamps) y se envían `CoreCmd::Ajustar*`/`Elegir*`; en `App::save` se vuelcan a `eframe::set_value`. Ruta observada en Windows: `%APPDATA%\VozLink\data\app.ron` (se comprobó que guardaba `apodo:"GIGAHERTZ"`, etc.). `main.rs` ahora llama a `VozLinkApp::new(cc)` (antes pasaba sólo el `egui::Context`).
- **Confirmaciones**: `enum Confirmacion { CerrarSala, Expulsar { id, nombre }, Bloquear { id, nombre } }`. En `cabecera_sala`, el botón «Cerrar sala» del anfitrión ya no cierra directamente: abre un `egui::Modal`; el invitado sigue saliendo directo. Los botones «Bloquear»/«Expulsar» de cada participante abren el modal en vez de enviar el comando. `mostrar_confirmacion` se llama al final de `App::ui`; se cierra con Cancelar, Escape o clic fuera (`ModalResponse::should_close()`), y al confirmar envía el `CoreCmd` correspondiente. Si se sale de la sala, se limpia la confirmación.
- **Diseño adaptable**: `ANCHO_COLUMNAS = 860.0`. En `vista_lobby` y `vista_sala`, si `ui.available_width() < ANCHO_COLUMNAS` las tarjetas se apilan en una columna; si no, se usan dos columnas como antes.
- **Badge «Con PIN»**: ver sección 2 (`EstadoSala.sala_con_pin`); antes los invitados no lo veían.
- Los helpers de estilos son `pub(crate)` para que los use `vistas.rs`; la paleta tiene campos `pub(crate)`.
- Pruebas de UI: se conservaron las 3 de `estilos.rs` y se añadieron en `gui/mod.rs` `las_preferencias_por_defecto_son_sensatas` y `las_preferencias_van_y_vuelven_por_eframe` (implementan un `AlmacenEnMemoria` que cumple `eframe::Storage`).

Verificación manual hecha (sin dejarla como prueba automática): se lanzó `target\debug\vozlink.exe`, se creó una sala desde la UI, se vio el roster y el estado de audio, se pulsó «Audio silenciado» y se reflejaron los badges «Silenciado»/«Ensordecido»; se comprobó que `app.ron` guardaba las preferencias; se comprobó salida limpia con código 0 (`WM_CLOSE`) y que no había eventos de crash de `vozlink` en el Visor de eventos. **No se llegó a pulsar el modal de confirmación en la prueba visual** (se hizo un clic en coordenadas obsoletas después de que cambiara el layout); su lógica compila y está aislada, pero conviene una prueba visual/prueba de UI si se quiere más cobertura.

---

## 6. CI

Nuevo `.github/workflows/ci.yml`:

- Disparadores: `push` a `main`, `pull_request` y `workflow_dispatch`.
- `permissions: contents: read`; `env: CARGO_TERM_COLOR=always`, `RUST_BACKTRACE=1`.
- Un job `calidad` en `windows-latest`, `timeout-minutes: 30`:
  1. `actions/checkout@v4`
  2. `dtolnay/rust-toolchain@stable` con `rustfmt` y `clippy`
  3. `Swatinem/rust-cache@v2`
  4. `cargo fmt --all -- --check`
  5. `cargo clippy --all-targets -- -D warnings`
  6. `cargo test --all-targets`
  7. `cargo build --release --bin vozlink`
- El YAML se validó localmente con PyYAML (`jobs: ['calidad']`). Se ejecutó en GitHub tras el push: run `49530299075` (<https://github.com/iseaprojects/vozlink/actions/runs/49530299075>), **conclusión `success`**, con todos los pasos verdes (formato, Clippy, pruebas y build release). `gh` está autenticado como `iseaprojects` con scopes `repo` y `workflow`.
- No se añadió workflow de release; el empaquetado sigue siendo `scripts/empaquetar.ps1` (no se puede ejecutar en CI sin las DLL de Steam).

---

## 7. Documentación y empaquetado

- `README.md`: badge de CI, fila de ventajas de UI, fila y párrafo de audio en tiempo real, contador `59 pruebas`, párrafo de pruebas del núcleo/CI, tabla de estructura actualizada y limitación de persistencia parcial.
- `LEEME.txt`: confirmación de acciones destructivas y descripción de qué se guarda y qué no.
- `dist/VozLink-0.1.1-win64.zip` se regeneró con `scripts\empaquetar.ps1` (16 927 172 bytes; SHA-256 `9525208D7DD010AE05787ACE3BEBF0F075D44CD6B207EFA8022AA725D2F9972D`); **`dist/` y `target/` están en `.gitignore` y no se suben**. Se adjunta como asset de la release `v0.1.1`.
- `Cargo.toml`: `eframe = { version = "0.37.0", features = ["persistence"] }`, `serde = { version = "1", features = ["derive"] }`, `ringbuf = "0.6"`; `Cargo.lock` actualizado.

---

## 8. Verificación final ejecutada

| Comprobación | Resultado |
| --- | --- |
| `cargo fmt --check` | limpio |
| `cargo clippy --all-targets -- -D warnings` | limpio |
| `cargo test --all-targets` | **59 passed, 0 failed** (main y probe con 0) |
| `cargo build --bins` + `target\debug\vozlink-probe.exe suite` | **34 PASS, 0 FAIL** (Steam real, ejecución final tras todos los cambios) |
| `scripts\empaquetar.ps1` | release compilada, ZIP regenerado |
| Workflow CI en GitHub (run `49530299075`) | **success**; formato, Clippy, pruebas y build release verdes |
| Arranque/cierre de la ventana | abrió, creó sala, cerró con código 0; sin eventos de crash |
| Persistencia | `%APPDATA%\VozLink\data\app.ron` con `vozlink-preferencias` |

La sonda E2E cubre la red real de Steam; **no** verifica acústicamente micrófono/altavoz. No se ejecutaron benchmarks de audio.

---

## 9. Archivos que toca este commit (resumen)

- **Nuevos:** `.github/workflows/ci.yml`, `docs/TRABAJO_REALIZADO.md`, `src/core/{mod.rs,modelo.rs,estado.rs,nucleo.rs,texto.rs}`, `src/core/estado/pruebas.rs`, `src/gui/{mod.rs,estilos.rs,vistas.rs}`.
- **Modificados:** `Cargo.toml`, `Cargo.lock`, `README.md`, `LEEME.txt`, `src/main.rs`, `src/audio.rs`.
- **Eliminados:** `src/core.rs` (sustituido por `src/core/`), `src/gui.rs` (sustituido por `src/gui/`).
- `git diff --stat` verá borrados + archivos nuevos porque el split no fue detectado como rename; revisar con `git show --stat`.
- `dist/` y `target/` no se versionan.

---

## 10. Qué queda pendiente / próximos pasos sugeridos

1. **Seguridad del bootstrap de Steam** (no se tocó): `steam_bootstrap.rs` descarga `steamcmd.zip`, lo extrae y ejecuta `steamcmd.exe` sin verificar firma/hash y en una carpeta temporal predecible `%TEMP%\vozlink-steam-<pid>`; además usa `curl`/`tar` del `PATH`. Verificar Authenticode/SHA-256, usar directorio temporal único con permisos restrictivos o quitar la descarga automática. Revisar también los términos de Valve sobre redistribuir sus DLL.
2. **Fuerza bruta del PIN** (no se tocó): no hay límite de intentos; considerar longitud mínima y *backoff*/bloqueo temporal por SteamID.
3. **Audio RT**: eliminar la posible asignación de `Interpolador.salida` en callback (preasignar/ring fijo), revisar `mono_out` si el buffer del dispositivo supera 8192 frames, y sustituir el aviso `sync_channel` del callback de captura si se busca RT estricto. Medir *underruns* con hardware real. Valorar jitter buffer adaptativo y remuestreo de mayor calidad.
4. **Pruebas**: el modal de confirmación no tiene prueba visual/automatizada; se podría cubrir con egui headless o una prueba de la lógica de estado de `Confirmacion`. También faltan pruebas de integración de `Nucleo` (canales reales) y de `AudioShared` bajo concurrencia.
5. **CI en GitHub**: comprobar la primera ejecución del workflow tras el push (`gh run list --workflow ci.yml` / `gh run watch`). Si falla por versión de Rust o por el runner, ajustar. `rust-version = "1.98"` en `Cargo.toml` pero CI usa estable; opcionalmente fijar toolchain.
6. **Features de producto no hechas**: *push-to-talk* con atajo global, marcas de tiempo en el registro, exportar registro, confirmación para salir como invitado, migración de anfitrión, historial de salas. La persistencia guarda preferencias, pero no PIN, código de sala, bloqueos ni volumen por persona (por diseño).
7. **Higiene**: la etiqueta/release `v0.1.0` sigue apuntando al commit anterior (`32832be`) y conserva su ZIP antiguo. Esta tanda está publicada como `v0.1.1`; para próximos cambios, subir `Cargo.toml`, regenerar con `scripts\empaquetar.ps1` y crear nueva etiqueta/release. `dist/` no está versionado.

---

## 11. Mapa rápido para el siguiente agente

- Tocar reglas de sala/roster/moderación → `src/core/estado.rs`; añadir pruebas en `src/core/estado/pruebas.rs` usando `RedFalsa`.
- Tocar canales/hilos entre UI, Steam y audio → `src/core/nucleo.rs`.
- Tocar vista/publicación → `EstadoSala::vista` (construye `AppView`) y `Nucleo::publicar_vista`.
- Tocar audio de salida → `RenderCmd` + `PlaybackEngine` + `Mixer` en `src/audio.rs`; el callback ya no comparte el mezclador.
- Tocar audio de captura → `hilo_captura`, `construir_entrada`, `Captura::procesar`.
- Tocar UI → `src/gui/vistas.rs` (pantallas) y `src/gui/estilos.rs` (widgets); estado/preferencias en `src/gui/mod.rs`.
- Añadir/ajustar CI → `.github/workflows/ci.yml`.
- Comprobación mínima antes de commitear:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --bins
.\target\debug\vozlink-probe.exe suite   # requiere red/Steam, ~1-2 min
```
