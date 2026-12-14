//! Cliente de Steam embebido: qué DLL hacen falta y cómo conseguirlas.
//!
//! `steam_api64.dll` (la del SDK, copiada por `build.rs`) es la única que se
//! enlaza al compilar. Para funcionar como GameServer anónimo **sin** Steam
//! abierto ni cuenta, `steam_api64.dll` carga en tiempo de ejecución el cliente
//! embebido de Valve:
//!
//! * `steamclient64.dll`
//! * `tier0_s64.dll`
//! * `vstdlib_s64.dll`
//!
//! Son las cuatro únicas DLL que necesita VozLink. No hay que copiar nada más
//! de la instalación de Steam ni instalar el cliente de Steam.
//!
//! Orden de búsqueda:
//! 1. Si las tres ya están junto al ejecutable, no se hace nada.
//! 2. Se toman de la instalación local de Steam (enlace duro → simbólico →
//!    copia), sin gastar espacio extra si se puede.
//! 3. Si no hay Steam instalado, se descarga el paquete oficial de SteamCMD
//!    desde el CDN de Valve, se ejecuta una vez en una carpeta temporal y se
//!    copian las tres DLL. No se instala nada en el sistema ni se toca el
//!    registro.

use std::io;
use std::path::{Path, PathBuf};

/// AppID público de pruebas de Steam ("Spacewar"). Es el que permite usar la
/// red P2P/relay sin cuenta, sin publicar una aplicación y sin claves.
pub const APP_ID: &str = "480";

/// Las tres DLL del cliente embebido que carga `steam_api64.dll`.
#[cfg(windows)]
pub const CLIENT_DLLS: [&str; 3] = ["steamclient64.dll", "tier0_s64.dll", "vstdlib_s64.dll"];
#[cfg(not(windows))]
pub const CLIENT_DLLS: [&str; 3] = ["libsteamclient.so", "libtier0_s64.so", "libvstdlib_s64.so"];

#[cfg(windows)]
const STEAMCMD_URL: &str = "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip";

/// Resumen de la preparación del entorno, para mostrarlo en el registro de la
/// aplicación.
#[derive(Debug, Clone)]
pub struct BootstrapReport {
    pub ready: bool,
    pub messages: Vec<String>,
}

/// Escribe `steam_appid.txt` (480) en el directorio actual y junto al `.exe`.
///
/// `steam_api64.dll` lee ese archivo antes de inicializar cuando Steam no está
/// gestionando el proceso; sin él no sabe a qué AppID pertenece.
pub fn write_steam_appid_file() {
    let _ = std::fs::write("steam_appid.txt", APP_ID);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let _ = std::fs::write(dir.join("steam_appid.txt"), APP_ID);
        }
    }
}

/// Prepara todo lo necesario para arrancar el GameServer anónimo. Devuelve el
/// veredicto y las líneas de registro generadas.
pub fn prepare_environment() -> BootstrapReport {
    let mut messages = Vec::new();
    write_steam_appid_file();
    let listo = ensure_steam_client_dlls(&mut messages);
    BootstrapReport {
        ready: listo,
        messages,
    }
}

/// `true` si las tres DLL del cliente embebido están en `dir`.
pub fn client_complete(dir: &Path) -> bool {
    CLIENT_DLLS.iter().all(|dll| dir.join(dll).is_file())
}

/// Garantiza que las tres DLL estén junto al ejecutable.
pub fn ensure_steam_client_dlls(messages: &mut Vec<String>) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        messages.push("[Steam] No se pudo localizar el ejecutable actual.".to_string());
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    if client_complete(dir) {
        return true;
    }

    if let Some(steam) = find_steam_dir() {
        let puestas = place_libraries(&steam, dir);
        if !puestas.is_empty() {
            messages.push(format!(
                "[Steam] Cliente embebido copiado desde {}: {}",
                steam.display(),
                puestas.join(", ")
            ));
        }
        if client_complete(dir) {
            return true;
        }
    }

    #[cfg(windows)]
    {
        if download_steam_client(dir, messages) && client_complete(dir) {
            return true;
        }
    }

    messages.push(format!(
        "[Steam] Faltan DLL del cliente embebido junto al ejecutable ({}). \
         Instala Steam una vez o copia {} en {}.",
        CLIENT_DLLS.join(", "),
        CLIENT_DLLS.join(", "),
        dir.display()
    ));
    false
}

/// Localiza la instalación de Steam en Windows consultando el registro.
#[cfg(windows)]
pub fn find_steam_dir() -> Option<PathBuf> {
    const CLAVES: [&str; 3] = [
        r"HKCU\Software\Valve\Steam",
        r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam",
        r"HKLM\SOFTWARE\Valve\Steam",
    ];

    for clave in CLAVES {
        let Ok(salida) = std::process::Command::new("reg")
            .args(["query", clave, "/v", "SteamPath"])
            .output()
        else {
            continue;
        };
        let texto = String::from_utf8_lossy(&salida.stdout);
        if let Some(ruta) = texto
            .lines()
            .find(|l| l.contains("SteamPath") || l.contains("InstallPath"))
            .and_then(|l| l.split("REG_SZ").nth(1))
            .map(str::trim)
            .filter(|r| !r.is_empty())
        {
            let ruta = PathBuf::from(ruta.replace('/', "\\"));
            if ruta.is_dir() {
                return Some(ruta);
            }
        }
    }

    // HKLM guarda el valor como InstallPath; se prueba también por si acaso.
    for clave in [
        r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam",
        r"HKLM\SOFTWARE\Valve\Steam",
    ] {
        let Ok(salida) = std::process::Command::new("reg")
            .args(["query", clave, "/v", "InstallPath"])
            .output()
        else {
            continue;
        };
        let texto = String::from_utf8_lossy(&salida.stdout);
        if let Some(ruta) = texto
            .lines()
            .find(|l| l.contains("InstallPath"))
            .and_then(|l| l.split("REG_SZ").nth(1))
            .map(str::trim)
            .filter(|r| !r.is_empty())
        {
            let ruta = PathBuf::from(ruta.replace('/', "\\"));
            if ruta.is_dir() {
                return Some(ruta);
            }
        }
    }

    for candidata in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        let ruta = PathBuf::from(candidata);
        if ruta.is_dir() {
            return Some(ruta);
        }
    }
    None
}

#[cfg(not(windows))]
pub fn find_steam_dir() -> Option<PathBuf> {
    for candidata in [
        "/usr/share/steam",
        "/usr/lib/steam",
        "/usr/local/share/steam",
    ] {
        let ruta = PathBuf::from(candidata);
        if ruta.join("steamclient.so").is_file() {
            return Some(ruta);
        }
    }
    None
}

/// Copia (o enlaza) las DLL que falten de `origen` a `destino`.
pub fn place_libraries(origen: &Path, destino: &Path) -> Vec<&'static str> {
    let mut puestas = Vec::new();
    for dll in CLIENT_DLLS {
        let destino_dll = destino.join(dll);
        if destino_dll.is_file() {
            continue;
        }
        let origen_dll = origen.join(dll);
        if !origen_dll.is_file() {
            continue;
        }
        if link_or_copy(&origen_dll, &destino_dll).is_ok() {
            puestas.push(dll);
        }
    }
    puestas
}

/// Enlace duro primero (no ocupa bytes extra y sobrevive a que se desinstale
/// Steam); si el volumen no lo admite, enlace simbólico; y si no, copia.
pub fn link_or_copy(origen: &Path, destino: &Path) -> io::Result<()> {
    let origen = origen
        .canonicalize()
        .unwrap_or_else(|_| origen.to_path_buf());

    if let Ok(meta) = std::fs::symlink_metadata(destino) {
        if meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "el destino es una carpeta",
            ));
        }
        let _ = std::fs::remove_file(destino);
    }

    if std::fs::hard_link(&origen, destino).is_ok() {
        return Ok(());
    }
    #[cfg(unix)]
    if std::os::unix::fs::symlink(&origen, destino).is_ok() {
        return Ok(());
    }
    #[cfg(windows)]
    if std::os::windows::fs::symlink_file(&origen, destino).is_ok() {
        return Ok(());
    }
    std::fs::copy(&origen, destino).map(|_| ())
}

/// Busca un archivo por nombre dentro de un árbol de directorios.
#[cfg(windows)]
fn find_file(dir: &Path, nombre: &str, hondura: u8) -> Option<PathBuf> {
    if hondura == 0 {
        return None;
    }
    let entradas = std::fs::read_dir(dir).ok()?;
    let mut subcarpetas = Vec::new();
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if ruta.is_dir() {
            subcarpetas.push(ruta);
            continue;
        }
        if ruta
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(nombre))
        {
            return Some(ruta);
        }
    }
    for sub in subcarpetas {
        if let Some(hallado) = find_file(&sub, nombre, hondura - 1) {
            return Some(hallado);
        }
    }
    None
}

/// Descarga el stub oficial de SteamCMD, lo ejecuta una vez en una carpeta
/// temporal para que se baje el cliente, y copia las tres DLL junto al `.exe`.
#[cfg(windows)]
fn download_steam_client(destino: &Path, messages: &mut Vec<String>) -> bool {
    use std::os::windows::process::CommandExt as _;
    use std::time::{Duration, Instant};

    const NO_WINDOW: u32 = 0x0800_0000;

    messages.push(
        "[Steam] No hay una instalación de Steam de la que copiar las DLL; se descargará \
         el cliente oficial de Valve (unos 150 MB la primera vez)."
            .to_string(),
    );

    let trabajo = std::env::temp_dir().join(format!("vozlink-steam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&trabajo);
    if std::fs::create_dir_all(&trabajo).is_err() {
        messages.push("[Steam] No se pudo crear la carpeta temporal.".to_string());
        return false;
    }

    let paquete = trabajo.join("steamcmd.zip");
    let descargado = std::process::Command::new("curl")
        .args(["-L", "-sS", "--fail", "--max-time", "180", "-o"])
        .arg(&paquete)
        .arg(STEAMCMD_URL)
        .status()
        .map(|estado| estado.success())
        .unwrap_or(false);
    if !descargado || !paquete.is_file() {
        messages.push(format!("[Steam] No se pudo descargar {STEAMCMD_URL}"));
        let _ = std::fs::remove_dir_all(&trabajo);
        return false;
    }

    let cliente = trabajo.join("cliente");
    if std::fs::create_dir_all(&cliente).is_err() {
        let _ = std::fs::remove_dir_all(&trabajo);
        return false;
    }
    let extraido = std::process::Command::new("tar")
        .arg("-xf")
        .arg(&paquete)
        .arg("-C")
        .arg(&cliente)
        .status()
        .map(|estado| estado.success())
        .unwrap_or(false);
    if !extraido {
        messages.push("[Steam] No se pudo extraer steamcmd.zip (¿falta tar?).".to_string());
        let _ = std::fs::remove_dir_all(&trabajo);
        return false;
    }

    let steamcmd = cliente.join("steamcmd.exe");
    if !steamcmd.is_file() {
        messages.push("[Steam] El paquete descargado no contiene steamcmd.exe.".to_string());
        let _ = std::fs::remove_dir_all(&trabajo);
        return false;
    }

    let _ = std::process::Command::new(&steamcmd)
        .arg("+quit")
        .current_dir(&cliente)
        .creation_flags(NO_WINDOW)
        .status();

    // El stub puede relevarse a sí mismo y seguir escribiendo después de
    // volver; se espera a que las tres DLL existan y su tamaño se estabilice.
    let limite = Instant::now() + Duration::from_secs(180);
    let mut estable = false;
    while Instant::now() < limite {
        let completo = CLIENT_DLLS.iter().all(|dll| {
            std::fs::metadata(cliente.join(dll))
                .map(|m| m.len() > 100_000)
                .unwrap_or(false)
        });
        if completo {
            if estable {
                break;
            }
            estable = true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    let mut copiadas = Vec::new();
    for dll in CLIENT_DLLS {
        if destino.join(dll).is_file() {
            continue;
        }
        let Some(origen) = find_file(&cliente, dll, 6) else {
            continue;
        };
        if std::fs::copy(&origen, destino.join(dll)).is_ok() {
            copiadas.push(dll);
        }
    }
    let _ = std::fs::remove_dir_all(&trabajo);

    if copiadas.is_empty() {
        messages.push("[Steam] La descarga no dejó las DLL esperadas.".to_string());
        return false;
    }
    messages.push(format!(
        "[Steam] Cliente embebido instalado junto al ejecutable: {}",
        copiadas.join(", ")
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_or_copy_funciona_en_un_directorio_temporal() {
        let base =
            std::env::temp_dir().join(format!("vozlink-test-bootstrap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let origen = base.join("origen.bin");
        let destino = base.join("destino.bin");
        std::fs::write(&origen, b"contenido").unwrap();
        link_or_copy(&origen, &destino).unwrap();
        assert_eq!(std::fs::read(&destino).unwrap(), b"contenido");

        // Un segundo intento sobre un destino existente también funciona.
        std::fs::write(&origen, b"otra cosa").unwrap();
        link_or_copy(&origen, &destino).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn client_complete_exige_las_tres_dll() {
        let base =
            std::env::temp_dir().join(format!("vozlink-test-complete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        for dll in CLIENT_DLLS {
            assert!(!client_complete(&base));
            std::fs::write(base.join(dll), b"x").unwrap();
        }
        assert!(client_complete(&base));
        let _ = std::fs::remove_dir_all(&base);
    }
}
