//! Códigos de sala.
//!
//! Un `AnonGameServer` de Steam tiene un SteamID64 con 12 bits fijos (universo
//! público + tipo de cuenta) y 52 bits útiles. VozLink los escribe en base36
//! como `VZ-XXXX-XXXX-XXXX`, fácil de dictar o pegar por chat. También se
//! acepta el SteamID64 decimal completo.

/// Bits fijos de un SteamID `AnonGameServer` del universo público.
pub const PREFIJO_ANON_GAMESERVER: u64 = 0x0140_0000_0000_0000;
/// Bits superiores (universo + tipo de cuenta).
pub const MASCARA_UNIVERSO_TIPO: u64 = 0xFFF0_0000_0000_0000;
/// Bits útiles: `Instance` (20 bits) + `AccountID` (32 bits).
pub const MASCARA_PAYLOAD: u64 = 0x000F_FFFF_FFFF_FFFF;

const ALFABETO: &[u8; 36] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const PREFIJO_CODIGO: &str = "VZ";

fn a_base36(mut valor: u64) -> String {
    if valor == 0 {
        return "0".to_string();
    }
    let mut digitos = Vec::with_capacity(13);
    while valor > 0 {
        digitos.push(ALFABETO[(valor % 36) as usize]);
        valor /= 36;
    }
    digitos.reverse();
    String::from_utf8(digitos).expect("el alfabeto es ASCII")
}

fn de_base36(texto: &str) -> Option<u64> {
    if texto.is_empty() {
        return None;
    }
    let mut valor: u64 = 0;
    for c in texto.chars() {
        let digito = c.to_digit(36)? as u64;
        valor = valor.checked_mul(36)?.checked_add(digito)?;
    }
    Some(valor)
}

/// Convierte un SteamID en código corto `VZ-XXXX-XXXX-XXXX`.
///
/// Si el ID no tiene el prefijo de los `AnonGameServer` públicos se devuelve en
/// decimal: no se inventa un código que luego no se podría reconstruir.
pub fn encode_room_code(steam_id: u64) -> String {
    if steam_id & MASCARA_UNIVERSO_TIPO != PREFIJO_ANON_GAMESERVER {
        return steam_id.to_string();
    }

    let payload = steam_id & MASCARA_PAYLOAD;
    let mut digitos = a_base36(payload);
    let bloques = digitos.len().max(8).div_ceil(4);
    while digitos.len() < bloques * 4 {
        digitos.insert(0, '0');
    }

    let mut codigo = String::with_capacity(3 + digitos.len() + digitos.len() / 4);
    codigo.push_str(PREFIJO_CODIGO);
    codigo.push('-');
    for (i, trozo) in digitos.as_bytes().chunks(4).enumerate() {
        if i > 0 {
            codigo.push('-');
        }
        codigo.push_str(std::str::from_utf8(trozo).expect("ASCII"));
    }
    codigo
}

/// Interpreta un código `VZ-…` (con o sin guiones, mayúsculas o minúsculas) o
/// un SteamID64 decimal. Devuelve el SteamID crudo.
pub fn decode_room_code(input: &str) -> Result<u64, String> {
    let limpio = input.trim();
    if limpio.is_empty() {
        return Err("Escribe un código de sala.".to_string());
    }

    // Un SteamID64 decimal completo (los AnonGameServer rondan los 17 dígitos).
    if limpio.chars().all(|c| c.is_ascii_digit()) && (15..=20).contains(&limpio.len()) {
        return limpio
            .parse::<u64>()
            .map_err(|_| "Ese número no es un SteamID válido.".to_string());
    }

    let mayusculas = limpio.to_ascii_uppercase();
    let sin_prefijo = mayusculas.strip_prefix(PREFIJO_CODIGO).ok_or_else(|| {
        "El código debe empezar por VZ- (por ejemplo, VZ-0028-AZ6X-0XSQ).".to_string()
    })?;
    let compacto: String = sin_prefijo
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .collect();
    if compacto.is_empty() {
        return Err("El código está vacío.".to_string());
    }
    if compacto.len() > 13 {
        return Err("El código es demasiado largo.".to_string());
    }

    let payload = de_base36(&compacto)
        .ok_or_else(|| "El código contiene caracteres no válidos.".to_string())?;
    if payload > MASCARA_PAYLOAD {
        return Err("Ese código no cabe en un SteamID.".to_string());
    }
    Ok(PREFIJO_ANON_GAMESERVER | payload)
}

/// Valida que el SteamID sea de un `AnonGameServer` público.
pub fn is_anon_game_server(steam_id: u64) -> bool {
    steam_id != 0 && steam_id & MASCARA_UNIVERSO_TIPO == PREFIJO_ANON_GAMESERVER
}

/// Formatea un SteamID crudo para mostrarlo en la interfaz.
pub fn display_id(steam_id: u64) -> String {
    encode_room_code(steam_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ida_y_vuelta_con_un_anon_gameserver_real() {
        let id = 90298541587297306;
        let code = encode_room_code(id);
        assert_eq!(code, "VZ-0028-AZ6X-0XSQ");
        assert_eq!(decode_room_code(&code).unwrap(), id);
        assert_eq!(decode_room_code("vz0028az6x0xsq").unwrap(), id);
        assert_eq!(decode_room_code("  VZ 0028 AZ6X 0XSQ ").unwrap(), id);
        assert_eq!(decode_room_code(&id.to_string()).unwrap(), id);
    }

    #[test]
    fn el_relleno_no_pierde_bits() {
        let id = PREFIJO_ANON_GAMESERVER | 1;
        assert_eq!(encode_room_code(id), "VZ-0000-0001");
        assert_eq!(decode_room_code("VZ-0000-0001").unwrap(), id);
        // El relleno con ceros a la izquierda no cambia el valor.
        assert_eq!(decode_room_code("VZ-0").unwrap(), PREFIJO_ANON_GAMESERVER);
        assert_eq!(decode_room_code("VZ-00000001").unwrap(), id);

        let max = PREFIJO_ANON_GAMESERVER | MASCARA_PAYLOAD;
        let code = encode_room_code(max);
        assert_eq!(decode_room_code(&code).unwrap(), max);
    }

    #[test]
    fn rechaza_codigos_invalidos() {
        assert!(decode_room_code("").is_err());
        assert!(decode_room_code("VZ-").is_err());
        assert!(decode_room_code("VZ-@@@@-@@@@").is_err());
        assert!(decode_room_code("CL-0028-AZ6X-0XSQ").is_err());
        assert!(decode_room_code("VZ-ZZZZ-ZZZZ-ZZZZ").is_err());
        assert!(decode_room_code("VZ-AAAAAAAAAAAAA").is_err());
        assert!(decode_room_code("hola").is_err());
    }

    #[test]
    fn un_steamid_normal_se_muestra_en_decimal() {
        let usuario = 76561198000000000;
        assert_eq!(encode_room_code(usuario), usuario.to_string());
        assert!(!is_anon_game_server(usuario));
    }
}
