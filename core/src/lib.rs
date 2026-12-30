//! Transport independent of the graphical frontend.
mod discovery;
mod wire;
use anyhow::{bail, ensure, Context, Result};
pub use discovery::{addresses, discover, local, Peer, PORT};
use rand::{rngs::OsRng, Rng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;
use wire::{Channel, CHUNK};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Offer {
    pub name: String,
    pub size: u64,
}

pub fn fresh_pin() -> String {
    format!("{:06}", OsRng.gen_range(0..1_000_000))
}

pub fn validate(name: &str) -> Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["LPT", "COM"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|suffix| suffix.chars().count() == 1 && suffix.contains(char::is_numeric))
    });
    ensure!(
        !reserved
            && !stem.is_empty()
            && name.len() <= 220
            && !name.ends_with(['.', ' '])
            && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            && !name.chars().any(|c| c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
        "Nombre incompatible. Cambia el nombre del archivo."
    );
    Ok(())
}

/// Only publish complete files. Do not overwrite existing files, even on a race.
pub fn publish(tmp: NamedTempFile, name: &str) -> Result<PathBuf> {
    validate(name)?;
    let dir = tmp.path().parent().unwrap().to_owned();
    let mut file = tmp;
    let (stem, ext) = name
        .rsplit_once('.')
        .map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    for index in 0..1000 {
        let to = dir.join(if index == 0 {
            name.to_string()
        } else {
            format!("{stem} ({index}){ext}")
        });
        match file.persist_noclobber(&to) {
            Ok(_) => return Ok(to),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => file = e.file,
            Err(e) => return Err(e.error.into()),
        }
    }
    bail!("Hay demasiadas copias con ese nombre")
}

fn authenticate(socket: TcpStream, pin: &str, sender: bool) -> Result<Channel> {
    ensure!(
        pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()),
        "Se necesitan seis cifras"
    );
    Channel::connect(socket, pin, sender)
        .context("Verifica el PIN actual y que el otro equipo esté libre")
}

pub fn send(
    socket: TcpStream,
    pin: &str,
    path: &Path,
    name: &str,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    validate(name)?;
    let mut input = File::open(path).context("No se pudo abrir el archivo")?;
    let meta = input.metadata()?;
    ensure!(meta.is_file(), "Selecciona un archivo");
    let offer = Offer {
        name: name.to_owned(),
        size: meta.len(),
    };
    let mut channel = authenticate(socket, pin, true)?;
    channel.send(&serde_json::to_vec(&offer)?)?;
    channel.timeout(100)?;
    ensure!(
        channel.read()? == b"accept",
        "El otro equipo rechazó el archivo o se agotó el tiempo"
    );
    channel.timeout(30)?;
    let mut digest = Sha256::new();
    let mut buf = vec![0; CHUNK];
    let mut done = 0;
    progress(done);
    while done < offer.size {
        let n = (offer.size - done).min(CHUNK as u64) as usize;
        input
            .read_exact(&mut buf[..n])
            .context("El archivo cambió durante el envío")?;
        digest.update(&buf[..n]);
        channel.send(&buf[..n])?;
        done += n as u64;
        progress(done);
    }
    channel.send(&digest.finalize())?;
    channel.timeout(300)?;
    ensure!(
        channel.read().context("No se pudo confirmar el guardado")? == b"saved",
        "Error al guardar"
    );
    Ok(())
}

pub const WAIT: Duration = Duration::from_secs(90);

pub fn receive(
    socket: TcpStream,
    pin: &str,
    dir: &Path,
    approve: impl FnOnce(&Offer) -> bool,
    mut progress: impl FnMut(u64),
    save: impl FnOnce(NamedTempFile, &str) -> Result<String>,
) -> Result<String> {
    let mut channel = authenticate(socket, pin, false)?;
    let offer: Offer = serde_json::from_slice(channel.read()?)?;
    validate(&offer.name)?;
    if !approve(&offer) {
        channel.send(b"reject")?;
        bail!("Solicitud rechazada o caducada")
    }
    std::fs::create_dir_all(dir)?;
    let mut file = NamedTempFile::new_in(dir).context("No se pudo crear el archivo temporal")?;
    channel.send(b"accept")?;
    let mut digest = Sha256::new();
    let mut done = 0;
    progress(done);
    while done < offer.size {
        let part = channel.read()?;
        ensure!(
            !part.is_empty() && part.len() <= CHUNK && part.len() as u64 <= offer.size - done,
            "Longitud inválida"
        );
        file.write_all(part)
            .context("No se pudo escribir. Comprueba el espacio disponible")?;
        digest.update(part);
        done += part.len() as u64;
        progress(done);
    }
    ensure!(
        channel.read()? == &digest.finalize()[..],
        "Falló la comprobación de integridad"
    );
    file.as_file().sync_all()?;
    let dest = save(file, &offer.name)?;
    // Local success remains true if the sender disappears after the last frame.
    let _ = channel.send(b"saved");
    Ok(dest)
}

#[cfg(test)]
mod tests;
