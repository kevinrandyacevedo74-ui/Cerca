//! HTTPS mailbox. Credentials, LAN authentication and payload encryption use
//! separate keys. The file key never leaves the linked clients.
use crate::{validate, Offer};
use anyhow::{anyhow, bail, ensure, Context, Result};
use chacha20poly1305::{
    aead::{Aead, Payload},
    KeyInit, XChaCha20Poly1305, XNonce,
};
use hkdf::Hkdf;
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

pub const DEFAULT_SERVER: &str = "https://cerca-api-production-9a78112d.up.railway.app";
const BLOCK: u64 = 1024 * 1024;
const MAX: u64 = 100 * BLOCK;

#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub user: String,
    pub label: String,
    pub id: String,
    token: String,
    secret: [u8; 32],
}
#[derive(Deserialize, Clone, Serialize, PartialEq)]
pub struct Device {
    pub id: String,
    pub label: String,
    pub online: bool,
}
#[derive(Deserialize, Clone)]
struct Envelope {
    id: String,
    sender: String,
    info: String,
    size: u64,
}
#[derive(Clone)]
pub struct Parcel {
    pub id: String,
    pub sender: String,
    pub info: Offer,
}
#[derive(Default)]
pub struct Mailbox {
    pub devices: Vec<Device>,
    pub pending: Vec<Parcel>,
}

#[derive(Clone)]
pub struct Api {
    agent: ureq::Agent,
    origin: String,
}

#[derive(Debug)]
pub struct Expired;
impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sesión cerrada. Vuelve a iniciar sesión.")
    }
}
impl std::error::Error for Expired {}

fn derive(key: &[u8], purpose: &str) -> [u8; 32] {
    let mut out = [0; 32];
    Hkdf::<Sha256>::new(Some(b"cerca-v2"), key)
        .expand(purpose.as_bytes(), &mut out)
        .unwrap();
    out
}

impl Session {
    pub fn lan_key(&self, from: &str, to: &str) -> [u8; 32] {
        derive(&self.secret, &format!("lan/{from}/{to}"))
    }
    fn cipher(&self, id: &str) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(&derive(&self.secret, &format!("parcel/{id}")).into())
    }
    fn seal(&self, id: &str, aad: &str, data: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0; 24];
        OsRng.fill_bytes(&mut nonce);
        let mut out = nonce.to_vec();
        out.extend(
            self.cipher(id)
                .encrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: data,
                        aad: aad.as_bytes(),
                    },
                )
                .map_err(|_| anyhow!("Error de cifrado"))?,
        );
        Ok(out)
    }
    fn open(&self, id: &str, aad: &str, data: &[u8]) -> Result<Vec<u8>> {
        ensure!(data.len() >= 40, "Archivo incompleto");
        self.cipher(id)
            .decrypt(
                XNonce::from_slice(&data[..24]),
                Payload {
                    msg: &data[24..],
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("El archivo no pasó la verificación"))
    }
}

impl Api {
    pub fn new(origin: &str) -> Result<Self> {
        let local = origin
            .strip_prefix("http://127.0.0.1:")
            .is_some_and(|x| x.parse::<u16>().is_ok());
        ensure!(
            origin.starts_with("https://") || local,
            "El servidor debe usar HTTPS"
        );
        let builder = ureq::Agent::config_builder();
        #[cfg(target_os = "linux")]
        let builder = if let Some(path) = std::env::var_os("SSL_CERT_FILE") {
            use ureq::tls::{Certificate, RootCerts, TlsConfig};
            let pem = std::fs::read_to_string(path)?;
            let certs: Vec<_> = pem
                .split_inclusive("-----END CERTIFICATE-----")
                .filter_map(|s| Certificate::from_pem(s.as_bytes()).ok())
                .collect();
            ensure!(
                !certs.is_empty(),
                "No se pudo cargar el almacén de certificados."
            );
            builder.tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::new_with_certs(&certs))
                    .build(),
            )
        } else {
            builder
        };
        let agent = builder
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(45)))
            .build()
            .into();
        Ok(Self {
            agent,
            origin: origin.trim_end_matches('/').into(),
        })
    }
    fn call(
        &self,
        session: Option<&Session>,
        route: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Vec<u8>> {
        let mut req = self.agent.post(format!("{}/v1/{route}", self.origin));
        if let Some(s) = session {
            req = req.header("authorization", format!("Bearer {}", s.token));
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut reply = req
            .send(body)
            .context("No se pudo contactar con Cerca. Revisa tu conexión.")?;
        match reply.status().as_u16() {
            200 | 204 => Ok(reply
                .body_mut()
                .with_config()
                .limit(BLOCK + 41)
                .read_to_vec()?),
            401 if session.is_some() => Err(Expired.into()),
            401 => bail!("Usuario o contraseña incorrectos."),
            409 => bail!("Ese usuario ya existe. Inicia sesión o elige otro nombre."),
            429 => bail!("Demasiados intentos. Espera un minuto."),
            404 => bail!("El archivo o dispositivo ya no está disponible."),
            507 => bail!("Buzón lleno. Descarga o descarta archivos pendientes."),
            n => bail!("El servidor respondió con el estado {n}."),
        }
    }

    pub fn auth(&self, signup: bool, user: &str, password: &str, label: &str) -> Result<Session> {
        let user = user.trim().to_ascii_lowercase();
        let label = label.trim().to_owned();
        ensure!(
            (3..=40).contains(&user.len())
                && user
                    .bytes()
                    .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || b"._-".contains(&x)),
            "Usa de 3 a 40 letras a-z, números, puntos, guiones o guiones bajos."
        );
        ensure!(
            (10..=128).contains(&password.chars().count()),
            "Usa una contraseña de 10 a 128 caracteres."
        );
        ensure!(
            !label.is_empty() && label.len() <= 48 && !label.chars().any(char::is_control),
            "Elige un nombre corto para el equipo."
        );
        let salt = Sha256::digest(format!("cerca-v2/account/{user}"));
        let mut root = Zeroizing::new([0u8; 32]);
        argon2::Argon2::default()
            .hash_password_into(password.as_bytes(), &salt, &mut *root)
            .map_err(|_| anyhow!("No se pudo proteger la contraseña"))?;
        let secret = derive(&*root, "storage");
        let proof = hex::encode(derive(&*root, "authentication"));
        let data = Zeroizing::new(serde_json::to_vec(
            &json!({"user":user,"label":label,"proof":proof}),
        )?);
        let reply = self.call(None, if signup { "signup" } else { "login" }, &[], &data)?;
        #[derive(Deserialize)]
        struct Credentials {
            id: String,
            token: String,
        }
        let Credentials { id, token } = serde_json::from_slice(&reply)?;
        ensure!(
            id.len() == 32 && token.len() == 64,
            "Credenciales no válidas"
        );
        Ok(Session {
            user,
            label,
            id,
            token,
            secret,
        })
    }
    pub fn sync(&self, s: &Session) -> Result<Mailbox> {
        #[derive(Deserialize)]
        struct List {
            devices: Vec<Device>,
            pending: Vec<Envelope>,
        }
        let list: List = serde_json::from_slice(&self.call(Some(s), "sync", &[], &[])?)?;
        let mut pending = Vec::new();
        for item in list.pending {
            let aad = format!("{}/{}/{}/info", item.sender, s.id, item.size);
            let info: Offer =
                serde_json::from_slice(&s.open(&item.id, &aad, &hex::decode(&item.info)?)?)?;
            validate(&info.name)?;
            ensure!(
                info.size == item.size && item.size <= MAX,
                "Tamaño incorrecto"
            );
            pending.push(Parcel {
                id: item.id,
                sender: item.sender,
                info,
            });
        }
        Ok(Mailbox {
            devices: list.devices,
            pending,
        })
    }
    pub fn revoke(&self, s: &Session, id: &str) -> Result<()> {
        self.call(Some(s), "revoke", &[("x-device", id)], &[])?;
        Ok(())
    }
    pub fn remove(&self, s: &Session, id: &str) -> Result<()> {
        self.call(Some(s), "remove", &[("x-parcel", id)], &[])?;
        Ok(())
    }
    pub fn upload(
        &self,
        s: &Session,
        to: &str,
        path: &Path,
        info: &Offer,
        mut progress: impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        validate(&info.name)?;
        let mut file = File::open(path)?;
        let size = info.size;
        ensure!(
            size == file.metadata()?.len(),
            "Vuelve a elegir el archivo."
        );
        ensure!(
            size <= MAX,
            "Por Internet el máximo es 100 MB. Usa la red local para archivos mayores."
        );
        let mut bytes = [0; 16];
        OsRng.fill_bytes(&mut bytes);
        let id = hex::encode(bytes);
        let base = format!("{}/{to}/{size}", s.id);
        let meta = hex::encode(s.seal(&id, &format!("{base}/info"), &serde_json::to_vec(info)?)?);
        progress(0)?;
        self.call(
            Some(s),
            "begin",
            &[],
            &serde_json::to_vec(&json!({"id":id,"to":to,"size":size,"info":meta}))?,
        )?;
        let result = (|| {
            for i in 0..size.div_ceil(BLOCK).max(1) {
                let mut data = vec![0; (size - i * BLOCK).min(BLOCK) as usize];
                file.read_exact(&mut data)?;
                let sealed = s.seal(&id, &format!("{base}/{i}"), &data)?;
                self.call(
                    Some(s),
                    "put",
                    &[("x-parcel", &id), ("x-index", &i.to_string())],
                    &sealed,
                )?;
                progress(i * BLOCK + data.len() as u64)?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = self.remove(s, &id);
        }
        result
    }
    pub fn download(
        &self,
        s: &Session,
        p: &Parcel,
        dir: &Path,
        mut progress: impl FnMut(u64) -> Result<()>,
    ) -> Result<NamedTempFile> {
        validate(&p.info.name)?;
        std::fs::create_dir_all(dir)?;
        let mut tmp = NamedTempFile::new_in(dir)?;
        let size = p.info.size;
        ensure!(size <= MAX, "Tamaño no válido");
        progress(0)?;
        for i in 0..size.div_ceil(BLOCK).max(1) {
            let data = self.call(
                Some(s),
                "get",
                &[("x-parcel", &p.id), ("x-index", &i.to_string())],
                &[],
            )?;
            let block = s.open(&p.id, &format!("{}/{}/{size}/{i}", p.sender, s.id), &data)?;
            ensure!(
                block.len() as u64 == (size - i * BLOCK).min(BLOCK),
                "Archivo incompleto"
            );
            tmp.write_all(&block)?;
            progress(i * BLOCK + block.len() as u64)?;
        }
        tmp.as_file().sync_all()?;
        Ok(tmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_blocks_are_bound_to_recipient_position_and_file() {
        let s = Session {
            user: "test".into(),
            label: "mobile".into(),
            token: "".into(),
            id: "1".into(),
            secret: [7; 32],
        };
        let mut data = s.seal("mail1", "a/b/3/0", b"abc").unwrap();
        assert_eq!(s.open("mail1", "a/b/3/0", &data).unwrap(), b"abc");
        assert!(s.open("mail2", "a/b/3/0", &data).is_err());
        assert!(s.open("mail1", "a/c/3/0", &data).is_err());
        assert!(s.open("mail1", "a/b/3/1", &data).is_err());
        data[24] ^= 1;
        assert!(s.open("mail1", "a/b/3/0", &data).is_err());
    }
}
