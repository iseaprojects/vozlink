//! Deja `steam_api64.dll` junto al ejecutable.
//!
//! `steamworks-sys` copia la DLL del SDK a su propio `OUT_DIR`, que no está en
//! la ruta de búsqueda del cargador de Windows. Este script la copia a
//! `target/<perfil>/` (y a `target/<perfil>/deps/`, que es donde Cargo ejecuta
//! los tests y binarios de prueba). Las otras tres DLL del cliente embebido
//! (`steamclient64.dll`, `tier0_s64.dll`, `vstdlib_s64.dll`) las coloca
//! `steam_bootstrap` en tiempo de ejecución, porque `steam_api64.dll` las carga
//! de forma diferida.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Ok(out) = env::var("OUT_DIR") else {
        return;
    };
    let out = PathBuf::from(out);
    // OUT_DIR = target/<perfil>/build/<crate>-<hash>/out
    let Some(perfil) = out.ancestors().nth(3) else {
        return;
    };

    let Some(origen) = buscar_dll(&out) else {
        println!(
            "cargo:warning=no se encontró steam_api64.dll en la salida de steamworks-sys; \
             cópiala junto al ejecutable antes de arrancarlo"
        );
        return;
    };

    let destinos = [
        perfil.join("steam_api64.dll"),
        perfil.join("deps").join("steam_api64.dll"),
    ];
    for destino in destinos {
        if let Some(padre) = destino.parent() {
            let _ = fs::create_dir_all(padre);
        }
        let _ = fs::copy(&origen, &destino);
    }
}

/// Busca `steam_api64.dll` en el `OUT_DIR` de `steamworks-sys` (hermano del
/// nuestro dentro de `target/<perfil>/build/`).
fn buscar_dll(out: &Path) -> Option<PathBuf> {
    let build = out.parent()?.parent()?;
    let entradas = fs::read_dir(build).ok()?;
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        if !ruta
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("steamworks-sys-"))
        {
            continue;
        }
        for sub in ["out", "out/lib", "out/lib/win64"] {
            let candidato = ruta.join(sub).join("steam_api64.dll");
            if candidato.is_file() {
                return Some(candidato);
            }
        }
        if let Ok(interior) = fs::read_dir(ruta.join("out")) {
            for e in interior.flatten() {
                let candidato = e.path().join("steam_api64.dll");
                if candidato.is_file() {
                    return Some(candidato);
                }
            }
        }
    }
    None
}
