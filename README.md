<div align="center">

<img src="docs/logo.svg" alt="VozLink" width="112" />

# VozLink

**Charlas de voz privadas por la red de Steam, sin cuentas ni registro.**

Una app de escritorio en Rust, estilo Discord y sólo voz por ahora, que abre un
*GameServer* anónimo de Steam (AppID 480) y conecta a los participantes por la
red **SDR** de Valve.

[![Release](https://img.shields.io/github/v/release/iseaprojects/vozlink?style=flat-square&label=release&color=5865F2)](https://github.com/iseaprojects/vozlink/releases/latest)
[![CI](https://github.com/iseaprojects/vozlink/actions/workflows/ci.yml/badge.svg)](https://github.com/iseaprojects/vozlink/actions/workflows/ci.yml)
[![Windows](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square&logo=windows11&logoColor=white)](#-descarga)
[![Rust](https://img.shields.io/badge/Rust-1.98%2B-CE422B?style=flat-square&logo=rust&logoColor=white)](#-compilar-y-probar)
[![Steam AppID 480](https://img.shields.io/badge/Steam-AppID%20480-1B2838?style=flat-square&logo=steam&logoColor=white)](#-cómo-funciona)
[![egui 0.37](https://img.shields.io/badge/UI-egui%200.37-5865F2?style=flat-square)](#-compilar-y-probar)
[![Opus](https://img.shields.io/badge/Audio-Opus%2032%20kbps-3DD68C?style=flat-square)](#3-audio)
[![MIT](https://img.shields.io/badge/Licencia-MIT-F0B232?style=flat-square)](#licencia)

<img src="docs/captura.png" alt="Lobby de VozLink" width="840" />

<sub>Lobby de VozLink: tu código de proceso, crear una sala, unirse con un código y el registro en vivo.</sub>

</div>

---

## ✨ Qué es VozLink

VozLink es un chat de voz para grupos pequeños que **no necesita cuenta de Steam,
ni login, ni claves de API, ni abrir puertos en el router**. Cada proceso se
registra como servidor de juego anónimo (`AnonGameServer`) y se identifica ante
los demás con un código fácil de compartir.

| | |
| --- | --- |
| 🎙️ **Voz clara** | Opus a 48 kHz mono, 32 kbps, tramas de 20 ms, puerta de ruido ajustable, FEC/PLC y *jitter buffer*. |
| 🔐 **Cero cuentas** | GameServer anónimo de Steam (AppID 480). No hay registro, login ni claves. |
| 🧭 **Código de sala** | Comparte un código `VZ-XXXX-XXXX-XXXX` (o tu SteamID). PIN opcional de hasta 12 dígitos. |
| 🌐 **Sin abrir puertos** | Transporte SDR de Steam: ruta directa P2P con ICE y, si falla, *relay* de Valve. |
| 👥 **Hasta 16 personas** | Anfitrión + 15 invitados, con roster en vivo, silencio, sordera y volumen por persona. |
| 🛡️ **Moderación** | El anfitrión puede expulsar o bloquear por SteamID, y desbloquear cuando quiera. |
| 📊 **Telemetría visible** | Ruta (directa o relay), puerto virtual, ping de aplicación y de transporte, tramas y descartes. |
| 🪟 **Interfaz en español** | Ventana oscura con `egui`/`eframe`, diseño adaptable a ventanas estrechas, confirmaciones antes de expulsar o cerrar la sala, preferencias persistentes y panel de registro redimensionable. |
| ⚡ **Audio en tiempo real** | El callback de salida es dueño de su mezclador (ranuras fijas con buffers preasignados) y recibe las tramas por un anillo SPSC: sin locks ni reservas de memoria en el camino normal. |

---

## 📥 Descarga

Entra en **[Releases](https://github.com/iseaprojects/vozlink/releases/latest)** y descarga el ZIP de la última versión (`VozLink-<versión>-win64.zip`). Ahí mismo están las notas de cada versión y su SHA-256.

**Requisitos:** Windows 10/11 de 64 bits y micrófono + altavoces o auriculares.
El ZIP ya incluye el cliente embebido de Steam: no hace falta tener Steam
instalado, abierto ni una cuenta de Steam.

1. Descomprime el ZIP.
2. Ejecuta `vozlink.exe`.
3. Si Windows SmartScreen avisa (el ejecutable no está firmado), pulsa **Más información → Ejecutar de todas formas**.
4. La primera vez, Windows pedirá permiso de firewall: **permite el acceso en redes privadas**.

<details>
<summary><strong>Contenido del ZIP</strong></summary>

```text
VozLink/
├── vozlink.exe         La aplicación
├── steam_api64.dll     Biblioteca de enlace de Steam
├── steamclient64.dll   Cliente embebido de Steam
├── tier0_s64.dll       Soporte del cliente de Steam
├── vstdlib_s64.dll     Soporte del cliente de Steam
├── steam_appid.txt     AppID 480 (Spacewar)
└── LEEME.txt           Guía rápida en texto plano
```

</details>

---

## 🚀 Cómo se usa

### Crear una sala (anfitrión)

1. Escribe tu **apodo**.
2. En **Crear una sala**, pon un nombre y, si quieres, un **PIN** (sólo dígitos).
3. Pulsa **Crear sala** y comparte el código `VZ-...` que aparece en la cabecera.
4. Cuando alguien entre, lo verás en **Participantes** con su ruta, ping y tramas recibidas.

### Unirse (invitado)

1. Escribe tu **apodo**.
2. En **Unirse a una sala**, pega el código `VZ-...` (o el SteamID en decimal) y el PIN si lo hay.
3. Si la conexión directa falla o tarda, marca **Forzar ruta por relay de Steam**.
4. Pulsa **Unirse** (o Intro en el campo del código).

> [!NOTE]
> Para probar entre dos personas en el mismo PC hace falta abrir **dos procesos** de VozLink: cada uno recibe su propio SteamID anónimo.

### Controles en la sala

| Zona | Qué hace |
| --- | --- |
| **Barra inferior** | Micrófono (silencio) y audio (sordera: silencia salida y micro; al desactivarla se recupera el estado anterior). Medidor de nivel con marca del umbral y contadores TX/RX. |
| **Participantes** | Anillo verde en quien habla, etiquetas de anfitrión / silenciado / ensordecido, volumen por persona (0–150 %) y, para el anfitrión, **Expulsar** y **Bloquear**. |
| **Audio** | Micrófono y altavoz, botón para refrescar dispositivos, ganancia del micro, puerta de ruido y volumen general. |
| **Sesión y audio** | Tramas enviadas y recibidas, bytes, tramas ocultas (PLC/FEC), descartes del *jitter buffer*, errores y bloques de captura perdidos. |
| **Enlace** | Ruta, puerto virtual, ping de aplicación y de transporte (anfitrión o invitado). |
| **Invitados bloqueados** | Sólo anfitrión: lista de bloqueados con botón **Desbloquear**. |
| **Registro** | Panel inferior redimensionable con todo lo que ocurre; se puede copiar, limpiar u ocultar desde la cabecera. |

> [!IMPORTANT]
> Cada proceso recibe un SteamID anónimo nuevo al arrancar y **el bloqueo es por SteamID**. Mientras la misma ventana siga abierta, la persona bloqueada no puede volver a entrar; si cierra VozLink y lo abre de nuevo tendrá otra identidad. Los bloqueos se recuerdan mientras viva el proceso del anfitrión.

---

## 🧠 Cómo funciona

### 1. Steam anónimo (GameServer, AppID 480)

`vozlink.exe` enlaza `steam_api64.dll` y, al arrancar, coloca a su lado las tres DLL del cliente embebido (`steamclient64.dll`, `tier0_s64.dll`, `vstdlib_s64.dll`). Con `Server::init(..., ServerMode::NoAuthentication, ...)` y `log_on_anonymous()` Valve asigna al proceso un **SteamID de tipo `AnonGameServer`**: esa es su dirección en la red.

- El código de sala lleva el prefijo `VZ` y codifica el SteamID anónimo en base 36: `VZ-XXXX-XXXX-XXXX` (los SteamID pequeños se muestran en dos bloques, `VZ-XXXX-XXXX`). También se acepta el SteamID en decimal.
- El socket activa `IP_AllowWithoutAuth=1`: sin eso Steam pediría un *ticket* que dos servidores anónimos no tienen.

### 2. Sala en estrella

Todos los invitados hablan **sólo con el anfitrión**; él decodifica cada voz, la mezcla en su equipo y reenvía el paquete Opus original a los demás.

```text
Invitado A  ──────▶  ┌──────────────┐  ──────▶  Invitado B
Invitado B  ──────▶  │  ANFITRIÓN   │  ──────▶  Invitado A
Invitado C  ──────▶  │    (id 1)    │  ──────▶  todos
                     └──────────────┘
```

- El **anfitrión** escucha en dos puertos virtuales: `vport 0` (ruta directa con ICE) y `vport 1` (sólo *relay* SDR).
- Cada **invitado** conecta únicamente con el anfitrión, se identifica con `HELLO` (apodo + PIN) y recibe su número (`id`) en `WELCOME`.
- El anfitrión reenvía a los demás invitados el paquete Opus original con el `sender` reescrito a su id asignado; su propio audio sale directo a todos.
- El **control** (altas, bajas, roster, estado, moderación, ping) va por mensajes **fiables**; el **audio** va por mensajes **no fiables** para no acumular retraso.
- Si el anfitrión cierra la sala o se cae, la sala se cierra para todos.

### 3. Audio

| Pieza | Valor |
| --- | --- |
| Códec | Opus en Rust puro (`opus1`), sin dependencias C |
| Formato | 48 kHz mono, tramas de 20 ms (960 muestras) |
| Bitrate | 32 kbps VBR restringido, complejidad 5, FEC en banda (10 % pérdida estimada) |
| Captura | `cpal` (WASAPI en Windows); remuestreo lineal con estado si el dispositivo no va a 48 kHz |
| Puerta de ruido | Umbral RMS ajustable (-54 a -16 dB, por defecto ≈ -36.5 dB), 280 ms de estancia tras dejar de hablar |
| Ganancia de micro | -12 a +18 dB (por defecto 0 dB) |
| *Jitter buffer* | 40 ms de prebuffer por participante, tope de 200 ms (descarta lo más viejo) |
| Pérdidas | Huecos pequeños se ocultan con FEC (última trama perdida) o PLC de Opus |
| Mezcla | Suma de participantes con volumen propio (0–150 %) y volumen general (0–150 %), limitador suave `tanh(0.8x)/0.8` |
| Mantenimiento | Aviso de silencio (trama vacía) cada 500 ms; el audio sólo se envía con la puerta abierta y sin silenciar |

Hilos: **interfaz** (principal), **núcleo**, **Steam** y **audio**. Los streams de `cpal` viven en su hilo de control; captura y reproducción corren en callbacks del sistema.

**Tiempo real.** El callback de captura escribe muestras mono en un anillo SPSC (sin clonar un `Vec` por bloque); el hilo de captura lo vacía, remuestrea y codifica. Al recibir voz, el hilo de control la decodifica y entrega las tramas PCM por otro anillo SPSC al callback de salida. Ese callback es el único dueño del mezclador, así que nunca toma un mutex ni reserva memoria en el camino normal. Los descartes del jitter buffer y quién está hablando se comparten con atómicos o con estructuras que sólo toca el hilo de control, nunca el callback.

<details>
<summary><strong>Protocolo binario (v1)</strong></summary>

Cada mensaje empieza por `VZ`, versión `1` y tipo:

| Tipo | Nombre | Campos |
| --- | --- | --- |
| 1 | `HELLO` | apodo, PIN |
| 2 | `WELCOME` | `your_id`, `host_id`, nombre de sala |
| 3 | `REJECT` | código, motivo |
| 4 | `ROSTER` | nº, [`id`, `flags` (anfitrión/silenciado/ensordecido), nombre] |
| 5 | `AUDIO` | `sender`, `seq`, `flags` (voz), bytes Opus |
| 6 | `STATE` | silenciado, ensordecido |
| 7 | `BYE` | — |
| 8 | `ROOM_CLOSED` | — |
| 9 | `PING` | nonce |
| 10 | `PONG` | nonce |

Límites: 16 participantes, apodo 24 caracteres (48 bytes UTF-8), sala 40 caracteres (80 bytes), PIN 12 dígitos, motivo 160 bytes, audio 1275 bytes (una trama Opus cabe siempre). Códigos de rechazo: genérico, versión incompatible, PIN incorrecto, sala llena, expulsado, bloqueado, sala cerrada y nombre inválido.

`PING`/`PONG` de aplicación se envían cada 2 s y dan el RTT que se muestra en la interfaz; el transporte añade su propia sonda para el ping de Steam.

</details>

---

## 🔨 Compilar y probar

Requisitos: Rust estable (probado con 1.99.1, `x86_64-pc-windows-msvc`) y Visual Studio Build Tools. No hace falta CMake ni librerías externas: Opus está implementado en Rust puro.

```powershell
cargo build --release --bin vozlink     # → target\release\vozlink.exe
cargo test                              # 59 pruebas unitarias y del núcleo
cargo clippy --all-targets -- -D warnings
cargo run --release                     # abre la ventana
```

`build.rs` copia `steam_api64.dll` desde la salida de `steamworks-sys` a `target\<perfil>\` (y a `deps\`, donde Cargo ejecuta tests y binarios de prueba).

Las pruebas de `src/core/estado/pruebas.rs` sustituyen Steam por una red falsa en memoria y el audio por una lista de efectos: cubren altas, PIN, aforo, expulsión, bloqueo y desbloqueo, roster, reenvío de audio, timeouts, PING/PONG y apagado sin red ni hardware. La integración continua (`.github/workflows/ci.yml`) ejecuta formato, Clippy, pruebas y build release en `windows-latest`.

### Sonda de extremo a extremo por Steam real

`src/bin/vozlink-probe.rs` usa el mismo núcleo, hilo de Steam e hilo de audio que la ventana, sin interfaz. El modo `suite` lanza procesos hijos reales (un anfitrión y varios invitados, cada uno con su propio GameServer anónimo) y comprueba 34 condiciones:

```powershell
cargo build --bins
.\target\debug\vozlink-probe.exe suite
```

Cubre: código anónimo de Steam, rechazo por PIN incorrecto, entrada de dos invitados, roster, RTT de aplicación en ambos sentidos, ruta forzada por relay, expulsión y reentrada, bloqueo y reintento desde el mismo proceso, desbloqueo y reentrada, salida voluntaria (`BYE`) y cierre de sala (`ROOM_CLOSED`). Última ejecución local: **34 PASS, 0 FAIL**.

> La sonda necesita acceso a los servidores de Steam y las DLL del cliente (las copia sola desde la instalación de Steam o, si faltan, desde el ZIP oficial de SteamCMD). No forma parte del paquete distribuido.

### Empaquetar

```powershell
powershell -ExecutionPolicy Bypass -File scripts\empaquetar.ps1
```

El script compila en release, deja la carpeta `dist\VozLink\` lista para usar y genera el ZIP `dist\VozLink-<versión>-win64.zip`:

```text
dist\VozLink\
├── vozlink.exe
├── steam_api64.dll
├── steamclient64.dll
├── tier0_s64.dll
├── vstdlib_s64.dll
├── steam_appid.txt      (480)
└── LEEME.txt
```

Las tres DLL del cliente se copian de la instalación de Steam local. Si `vozlink.exe` se ejecuta sin ellas, el arranque intenta copiarlas de Steam o, como último recurso, descargarlas del ZIP oficial de SteamCMD.

---

## 🧩 Estructura del proyecto

| Ruta | Contenido |
| --- | --- |
| `src/main.rs` | Arranque de la ventana (`eframe`): título, tamaño mínimo, tema oscuro |
| `src/gui/mod.rs` | Estado de la ventana, preferencias persistentes y confirmaciones |
| `src/gui/estilos.rs` | Paleta oscura, estilos y widgets reutilizables (botones, tarjetas, medidor) |
| `src/gui/vistas.rs` | Cabecera, lobby, sala, barra de voz, registro y `eframe::App` |
| `src/core/mod.rs` | Constantes y API pública del núcleo |
| `src/core/modelo.rs` | `AppView`, `CoreCmd` y modelos que lee la interfaz |
| `src/core/estado.rs` | Máquina de estados pura de la sala: roster, moderación, timeouts, PING/PONG |
| `src/core/estado/pruebas.rs` | Pruebas deterministas con red y audio simulados |
| `src/core/nucleo.rs` | Hilo envoltorio: canales, drena efectos y publica la vista |
| `src/core/texto.rs` | Limpieza de apodo, sala, PIN y motivos |
| `src/steam.rs` | Hilo de Steam: GameServer anónimo + `ISteamNetworkingSockets` (SDR), cola fiable, sondas, bloqueos |
| `src/audio.rs` | Audio: captura y salida `cpal`, anillos SPSC, puerta/ganancia, Opus, mezclador, jitter buffers, FEC/PLC |
| `src/protocol.rs` | Mensajes binarios, codificación/descodificación y límites |
| `src/code.rs` | Código de sala `VZ-...` ↔ SteamID anónimo |
| `src/steam_bootstrap.rs` | `steam_appid.txt`, localización/copia/descarga de las DLL del cliente |
| `src/bin/vozlink-probe.rs` | Sonda sin interfaz y suite E2E por Steam |
| `scripts/empaquetar.ps1` | Compilación release, empaquetado y ZIP |
| `.github/workflows/ci.yml` | CI: formato, Clippy, pruebas y build release |
| `docs/` | Logotipo y captura usados en este README |

---

## ⚠️ Limitaciones y notas

- **Sólo voz.** No hay chat de texto, pantalla compartida ni vídeo.
- **Persistencia parcial.** Se guardan apodo, nombre de sala, dispositivos elegidos, ganancia, puerta de ruido, volumen general, preferencia de relay y visibilidad del registro. No se guardan PIN, código de sala, bloqueos ni volumen por persona: eso dura lo que dure el proceso.
- **Una sala por proceso.** Para probar entre dos personas en el mismo PC hacen falta dos ventanas de VozLink.
- **El anfitrión es el centro.** Reenvía el audio de todos y mantiene el roster; si se va, la sala se cierra.
- **Verificación física de voz.** El pipeline (Opus ida y vuelta, FEC/PLC, mezcla, remuestreo, puerta de ruido) está cubierto por pruebas unitarias y el hilo de audio arranca en la sonda, pero la suite automática no reproduce micrófono real ni comprueba acústicamente altavoces: eso depende del hardware de cada equipo.
- **Privacidad.** El transporte lo cifra y autentica Steam (SDR); en ruta *relay*, Valve reenvía los paquetes cifrados. El anfitrión decodifica y reenvía el audio de los invitados, así que hay que confiar en él como en cualquier sala en estrella.
- **AppID 480 (Spacewar).** Es el AppID de pruebas de Valve para GameServer anónimos; Steam podría cambiar su política de uso en el futuro.
- **Bloqueo por SteamID anónimo.** Un proceso nuevo estrena identidad; ver la nota de uso.

---

## 🩺 Solución de problemas

| Síntoma | Qué mirar |
| --- | --- |
| **«Steam no disponible»** | Faltan `steam_api64.dll`, `steamclient64.dll`, `tier0_s64.dll` o `vstdlib_s64.dll` junto al ejecutable, o Steam no está instalado/actualizado. El registro muestra el detalle. |
| **«No se pudo conectar a la sala (tiempo agotado)»** | Código incorrecto, sala cerrada o red que bloquea UDP. Prueba a marcar **Forzar ruta por relay de Steam**. |
| **«La sala está llena»** | Ya hay 16 participantes (incluido el anfitrión). |
| **No se oye a nadie o no se envía voz** | En **Audio**, comprueba que el micro y el altavoz correctos están abiertos y que el medidor se mueve al hablar. Si te cortas al hablar, baja la **puerta de ruido**. El registro indica errores de apertura de dispositivos. |
| **Se oye con retraso o entrecortado** | Mira los descartes del *jitter buffer* y el ping; si la ruta directa va mal, usa el relay. |

---

## Licencia

[MIT](LICENSE) © 2026 iseaprojects
