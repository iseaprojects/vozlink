# VozLink

**Charlas de voz privadas por la red de Steam, sin cuentas ni registro.** Una app de escritorio en Rust (estilo Discord, sólo voz por ahora) que usa el **cliente embebido de Steam** para abrir un *GameServer* anónimo (AppID 480) y conectar a los participantes por la red **SDR** de Valve (`ISteamNetworkingSockets`).

- Interfaz oscura en español, hecha con `egui`/`eframe` 0.37.
- Anfitrión e invitados se encuentran con un **código de sala** `VZ-XXXX-XXXX-XXXX` (o el SteamID en decimal).
- Voz con **Opus** (48 kHz mono, 32 kbps, tramas de 20 ms), puerta de ruido, cancelación de pérdidas (FEC/PLC) y *jitter buffer*.
- Hasta **16 participantes** por sala (anfitrión + 15 invitados), con silencio, sordera, volumen por participante, expulsión y bloqueo.
- No hace falta cuenta de Steam, ni iniciar sesión, ni abrir puertos en el router: si la ruta directa P2P no sale, el tráfico va por los *relays* de Steam.

> Estado: voz únicamente. No hay chat de texto ni historial. La sala vive mientras siga abierto el proceso del anfitrión.

---

## Cómo funciona

### 1. Steam anónimo (GameServer, AppID 480)

`vozlink.exe` enlaza `steam_api64.dll` y, al arrancar, coloca a su lado las tres DLL del cliente embebido de Steam (`steamclient64.dll`, `tier0_s64.dll`, `vstdlib_s64.dll`). Con `Server::init(..., ServerMode::NoAuthentication, ...)` y `log_on_anonymous()` Valve asigna al proceso un **SteamID de tipo `AnonGameServer`**. Ese SteamID es la dirección del proceso y se codifica como código de sala.

- Sin cuenta, sin login, sin claves de API.
- El código de sala lleva el prefijo `VZ` y codifica el SteamID anónimo en base 36: `VZ-XXXX-XXXX-XXXX` (los SteamID pequeños se muestran en dos bloques, `VZ-XXXX-XXXX`). También se acepta el SteamID en decimal.
- `IP_AllowWithoutAuth=1` está activado en el socket: sin eso, Steam pediría un *ticket* que dos servidores anónimos no tienen.

### 2. Sala en estrella

```
           audio de todos
   Anfitrión  ◄─────────────  Invitado A
   (id 1)     ─────────────►
      ▲  │
      │  └──────────────────  Invitado B
      └───── audio de todos ──►
```

- El **anfitrión** escucha en dos puertos virtuales: `vport 0` (ruta directa con ICE) y `vport 1` (sólo *relay* SDR).
- Cada **invitado** conecta únicamente con el anfitrión, se identifica con `HELLO` (apodo + PIN) y recibe su número (`id`) en `WELCOME`.
- El anfitrión decodifica el audio de cada invitado, lo mezcla en su equipo y **reenvía el paquete Opus original** (con el `sender` reescrito al id asignado) a los demás invitados. El audio del anfitrión sale directo a todos.
- Los invitados nunca hablan entre sí directamente; todo pasa por el anfitrión. Si el anfitrión cierra la sala o se cae, la sala se cierra.
- El control (altas, bajas, roster, estado, moderación, ping) va por mensajes **fiables**; el audio va por mensajes **no fiables** para no acumular retraso.

### 3. Audio

| Pieza | Valor |
| --- | --- |
| Códec | Opus en Rust puro (`opus1`), sin dependencias C |
| Formato | 48 kHz mono, tramas de 20 ms (960 muestras) |
| Bitrate | 32 kbps VBR restringido, complejidad 5, FEC en banda (10 % pérdida estimada) |
| Captura | `cpal` (WASAPI en Windows), remuestreo lineal con estado si el dispositivo no va a 48 kHz |
| Puerta de ruido | Umbral RMS ajustable (-54 a -16 dB, por defecto ≈ -36.5 dB), 280 ms de estancia tras dejar de hablar |
| Ganancia de micro | -12 a +18 dB (por defecto 0 dB) |
| Jitter buffer | 40 ms de prebuffer por participante, tope de 200 ms (descarta lo más viejo) |
| Pérdidas | Huecos pequeños se ocultan con FEC (última trama perdida) o PLC de Opus |
| Mezcla | Suma de participantes con volumen propio (0–150 %) y volumen general (0–150 %), limitador suave `tanh(0.8x)/0.8` |
| Mantenimiento | Aviso de silencio (trama vacía) cada 500 ms; el audio sólo se envía con la puerta abierta y sin silenciar |

Hilos: la **interfaz** (hilo principal), el **núcleo** (`vozlink-nucleo`), **Steam** y **audio**. Los streams de `cpal` viven en su propio hilo de control; la captura y la reproducción corren en callbacks del sistema.

### 4. Protocolo

Cada mensaje empieza por `VZ`, versión `1` y tipo:

| Tipo | Nombre | Campos |
| --- | --- | --- |
| 1 | `HELLO` | apodo, PIN |
| 2 | `WELCOME` | `your_id`, `host_id`, nombre de sala |
| 3 | `REJECT` | código, motivo |
| 4 | `ROSTER` | nº, [`id`, `flags`(anfitrión/silenciado/ensordecido), nombre] |
| 5 | `AUDIO` | `sender`, `seq`, `flags`(voz), bytes Opus |
| 6 | `STATE` | silenciado, ensordecido |
| 7 | `BYE` | — |
| 8 | `ROOM_CLOSED` | — |
| 9 | `PING` | nonce |
| 10 | `PONG` | nonce |

Límites: 16 participantes, apodo 24 caracteres (48 bytes UTF-8), sala 40 caracteres (80 bytes), PIN 12 dígitos, motivo 160 bytes, audio 1275 bytes (una trama Opus cabe siempre). Códigos de rechazo: genérico, versión incompatible, PIN incorrecto, sala llena, expulsado, bloqueado, sala cerrada, nombre inválido.

Los mensajes de `PING`/`PONG` de aplicación se envían cada 2 s y dan el RTT que se muestra en la interfaz; el transporte añade su propia sonda para el ping de Steam.

---

## Uso

### Requisitos

- Windows 10/11 de 64 bits.
- Steam instalado (para las DLL del cliente). **No** hace falta cuenta ni tener Steam abierto.
- Micrófono y altavoces/auriculares.

### Arrancar

Desde la carpeta empaquetada `dist\VozLink\`:

```
vozlink.exe
```

La primera vez, Windows puede pedir permiso de firewall para `vozlink.exe` (usa un socket UDP local para el servidor de consultas de Steam). Basta permitirlo en redes privadas.

### Crear una sala (anfitrión)

1. Escribe tu **apodo**.
2. En **Crear una sala**, pon un nombre de sala y, si quieres, un **PIN** (sólo dígitos).
3. Pulsa **Crear sala**. La cabecera muestra tu código de sala (`VZ-...`); compártelo con tus invitados.
4. Cuando alguien entre, aparece en **Participantes** con su ruta (directa o relay SDR), puerto virtual, ping y tramas recibidas.

### Unirse (invitado)

1. Escribe tu **apodo**.
2. En **Unirse a una sala**, pega el código `VZ-...` (o el SteamID en decimal) y el PIN si lo hay.
3. Opcionalmente marca **Forzar ruta por relay de Steam** si la conexión directa falla o tarda.
4. Pulsa **Unirse** (o Intro en el campo del código).

### Controles en la sala

- **Barra inferior**: botón de micrófono (silencio) y de audio (sordera: silencia a la vez la salida y tu micro; al desactivarla se recupera el estado anterior), medidor de nivel con la marca amarilla del umbral y contadores TX/RX.
- **Participantes**: anillo verde en quien habla; etiquetas de anfitrión, silenciado, ensordecido; volumen por participante (0–150 %); el anfitrión puede **Expulsar** o **Bloquear**.
- **Audio**: selección de micrófono y altavoz, botón para actualizar dispositivos, ganancia del micro, puerta de ruido y volumen general.
- **Sesión y audio**: tramas enviadas/recibidas, bytes, tramas ocultas (PLC/FEC), descartes del jitter buffer, errores y bloques de captura perdidos.
- **Tu sala / Enlace con el anfitrión**: código para invitar, ruta, puerto virtual, ping de aplicación y de transporte.
- **Invitados bloqueados** (anfitrión): lista con botón **Desbloquear**.
- **Registro**: panel inferior redimensionable (arrastra el borde superior) con todo lo que va pasando; se puede copiar o limpiar y ocultar desde la cabecera.

### Notas sobre identidad y bloqueo

Cada proceso de VozLink recibe un SteamID anónimo nuevo al arrancar. **El bloqueo es por SteamID**: mientras la misma instalación siga abierta, la persona bloqueada no puede volver a entrar; si cierra VozLink y lo abre de nuevo, tendrá otro SteamID anónimo y podrá reintentarlo (el anfitrión puede volver a bloquearla). Los bloqueos se recuerdan mientras el proceso del anfitrión siga vivo.

---

## Compilar y probar

Requisitos: Rust estable (probado con 1.99.1, MSVC, `x86_64-pc-windows-msvc`) y las herramientas de Visual Studio Build Tools. No hace falta CMake ni librerías externas: Opus está implementado en Rust puro.

```powershell
cargo build --release --bin vozlink     # target\release\vozlink.exe
cargo test                              # 27 pruebas unitarias
cargo clippy --all-targets -- -D warnings
cargo run --release                     # abre la ventana
```

`build.rs` copia `steam_api64.dll` desde la salida de `steamworks-sys` a `target\<perfil>\` (y a `deps\`, donde Cargo ejecuta los tests).

### Sonda de extremo a extremo por Steam real

`src/bin/vozlink-probe.rs` usa el mismo núcleo, hilo de Steam y hilo de audio que la ventana, sin interfaz. El modo `suite` lanza procesos hijos reales (un anfitrión y varios invitados, cada uno con su propio GameServer anónimo) y comprueba 34 condiciones:

```powershell
cargo build --bins
.\target\debug\vozlink-probe.exe suite
```

Cubre: código anónimo de Steam, rechazo por PIN incorrecto, entrada de dos invitados, roster, RTT de aplicación en ambos sentidos, ruta forzada por relay, expulsión y reentrada, bloqueo y reintento desde el mismo proceso, desbloqueo y reentrada, salida voluntaria (`BYE`) y cierre de sala (`ROOM_CLOSED`). La última ejecución local: **34 PASS, 0 FAIL**.

> La sonda necesita acceso a los servidores de Steam y las DLL del cliente (las copia sola desde la instalación de Steam o, si faltan, desde el ZIP oficial de SteamCMD). No forma parte de `dist\VozLink\`.

### Empaquetar

```powershell
powershell -ExecutionPolicy Bypass -File scripts\empaquetar.ps1
```

Compila en release y deja en `dist\VozLink\`:

```
vozlink.exe
steam_api64.dll
steamclient64.dll
tier0_s64.dll
vstdlib_s64.dll
steam_appid.txt      (480)
LEEME.txt
```

Las tres DLL del cliente se copian de la instalación de Steam local (`steamclient64.dll`, `tier0_s64.dll`, `vstdlib_s64.dll`). Si `vozlink.exe` se ejecuta sin ellas, el arranque intenta copiarlas de Steam o, como último recurso, descargarlas con el ZIP oficial de SteamCMD.

---

## Estructura del proyecto

| Ruta | Contenido |
| --- | --- |
| `src/main.rs` | Arranque de la ventana (`eframe`), título, tamaño mínimo |
| `src/gui.rs` | Toda la interfaz `egui` en español, paleta oscura, barra de título oscura en Windows |
| `src/core.rs` | Hilo del núcleo: sala en estrella, roster, moderación, timeouts, PING/PONG, vista publicada `AppView` |
| `src/steam.rs` | Hilo de Steam: GameServer anónimo + `ISteamNetworkingSockets` (SDR), cola fiable, sondas de ping, bloqueos |
| `src/audio.rs` | Hilo de audio: captura `cpal` → puerta/ganancia → Opus → eventos; mezclador, jitter buffers, FEC/PLC, salida |
| `src/protocol.rs` | Mensajes binarios, codificación/decodificación y límites |
| `src/code.rs` | Código de sala `VZ-...` ↔ SteamID anónimo |
| `src/steam_bootstrap.rs` | `steam_appid.txt`, localización/copia/descarga de las DLL del cliente |
| `src/bin/vozlink-probe.rs` | Sonda sin interfaz y suite E2E por Steam |
| `scripts/empaquetar.ps1` | Compilación release y empaquetado en `dist\VozLink\` |

---

## Limitaciones y notas

- **Sólo voz.** No hay chat de texto, pantalla compartida ni vídeo.
- **Sin persistencia.** Apodo, sala, PIN, dispositivos, volúmenes y bloqueos viven sólo mientras el proceso está abierto.
- **Una sala por proceso.** Para probar entre dos personas en el mismo PC hacen falta dos ventanas de VozLink (dos procesos); cada una recibe su propio SteamID anónimo.
- **El anfitrión es el centro.** Su anfitrión reenvía el audio y mantiene el roster; si se va, la sala se cierra. Los invitados no se conectan entre sí.
- **Verificación física de voz.** El pipeline de audio (Opus ida y vuelta, FEC/PLC, mezcla, remuestreo, puerta de ruido) está cubierto por pruebas unitarias y el hilo de audio arranca en la sonda, pero la suite automática no reproduce micrófono real ni comprueba acústicamente altavoces: eso depende del hardware de cada equipo.
- **Privacidad.** El transporte lo cifra y autentica Steam (SDR); en ruta *relay*, Valve reenvía los paquetes cifrados. El anfitrión, en cambio, decodifica y reenvía el audio de los invitados, así que confía en él como en cualquier sala en estrella.
- **AppID 480 (Spacewar).** Es el AppID de pruebas de Valve para GameServer anónimos; Steam podría cambiar su política de uso en el futuro.
- **Bloqueo por SteamID anónimo.** Ver la nota anterior: un proceso nuevo estrena identidad.

## Solución de problemas

- **«Steam no disponible»**: faltan `steam_api64.dll`, `steamclient64.dll`, `tier0_s64.dll` o `vstdlib_s64.dll` junto al ejecutable, o Steam no está instalado/actualizado. El registro inferior muestra el detalle.
- **«No se pudo conectar a la sala (tiempo agotado)»**: código incorrecto, el anfitrión cerró la sala o la red bloquea UDP. Prueba a marcar **Forzar ruta por relay de Steam**.
- **«La sala está llena»**: ya hay 16 participantes (incluido el anfitrión).
- **No se oye a nadie / no se envía voz**: revisa en **Audio** que el micrófono y el altavoz correctos estén abiertos, que el medidor se mueva al hablar y baja la **puerta de ruido** si te cortas al hablar. El registro indica los errores de apertura de dispositivos.
- **Se oye con retraso o entrecortado**: mira los descartes del jitter buffer y el ping; si la ruta directa va mal, usa el relay.
