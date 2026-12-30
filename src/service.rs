use anyhow::{anyhow, Context, Result};
use cerca_core::{self as net, Offer, Peer, PORT};
use robius_file_picker::{FileDialog, LocalFile};
use std::{
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};
use tempfile::NamedTempFile;

#[derive(Clone)]
pub struct Selection {
    pub path: PathBuf,
    pub info: Offer,
    // Keeps the temporary copy of a content URI alive through the transfer.
    _local: Option<LocalFile>,
}

impl Selection {
    pub fn from_path(path: PathBuf, local: Option<LocalFile>) -> Result<Self> {
        let name = local
            .as_ref()
            .and_then(LocalFile::display_name)
            .or_else(|| path.file_name()?.to_str())
            .context("Nombre inválido")?
            .to_owned();
        net::validate(&name)?;
        let meta = path.metadata()?;
        anyhow::ensure!(meta.is_file(), "Elige solo un archivo");
        Ok(Self {
            path,
            info: Offer {
                name,
                size: meta.len(),
            },
            _local: local,
        })
    }
}

use crate::store;
use net::cloud::{Api, Device, Expired, Mailbox, Parcel, Session, DEFAULT_SERVER};
use std::{
    io::{Read, Write},
    time::Instant,
};

pub enum Stage {
    Idle,
    Waiting(String),
    Request(String, Offer, mpsc::Sender<bool>),
    Transfer(bool, Offer, u64),
    Success(String),
    Error(String),
}
pub struct State {
    pub account: Option<Session>,
    pub mailbox: Mailbox,
    pub peers: Vec<Peer>,
    pub stage: Stage,
    pub selection: Option<Selection>,
    pub warning: Option<String>,
    pub connected: bool,
    pub refresh: bool,
    dir: PathBuf,
    path: PathBuf,
    api: Api,
    socket: Option<TcpStream>,
    cancelled: bool,
}
pub type Shared = Arc<Mutex<State>>;
impl State {
    fn clear(&mut self) {
        self.account = None;
        self.mailbox = Mailbox::default();
        self.peers.clear();
        self.selection = None;
        self.connected = false;
        if self.path.exists() && std::fs::remove_file(&self.path).is_err() {
            self.warning = Some("No se pudo borrar la sesión local".into());
        }
    }
    fn finish(&mut self, result: Result<String>) {
        self.socket = None;
        self.cancelled = false;
        self.stage = match result {
            Ok(msg) if msg.is_empty() => Stage::Idle,
            Ok(msg) => Stage::Success(msg),
            Err(e) => {
                if e.is::<Expired>() {
                    self.clear();
                }
                Stage::Error(e.to_string())
            }
        };
        self.refresh = true;
    }
    pub fn can_cancel(&self) -> bool {
        self.socket.is_some()
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(s) = self.socket.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        self.stage = Stage::Waiting("Cancelando…".into());
    }
    fn progress(&mut self, sending: bool, info: &Offer, done: u64) -> Result<()> {
        anyhow::ensure!(!self.cancelled, "Transferencia cancelada");
        if let Stage::Transfer(_, _, n) = &mut self.stage {
            *n = done;
        } else {
            self.stage = Stage::Transfer(sending, info.clone(), done);
        }
        Ok(())
    }
    pub fn nearby(&self, id: &str) -> Option<Ipv4Addr> {
        self.peers.iter().find(|p| p.id == id).map(|p| p.ip)
    }
}

pub fn initial(dir: PathBuf) -> Shared {
    let path = store::path(&dir);
    let (account, devices) = match store::load(&path) {
        Ok((s, d)) => (Some(s), d),
        Err(_) => (None, vec![]),
    };
    Arc::new(Mutex::new(State {
        account,
        mailbox: Mailbox {
            devices,
            pending: vec![],
        },
        dir,
        path,
        api: Api::new(DEFAULT_SERVER).expect("Cerca HTTPS"),
        stage: Stage::Idle,
        peers: vec![],
        selection: None,
        warning: None,
        connected: false,
        refresh: true,
        socket: None,
        cancelled: false,
    }))
}
pub fn start(dir: PathBuf) -> Shared {
    let shared = initial(dir);
    let weak = Arc::downgrade(&shared);
    thread::spawn(move || {
        let mut next = Instant::now();
        while let Some(shared) = weak.upgrade() {
            thread::sleep(Duration::from_millis(400));
            let (api, account) = {
                let mut guard = shared.lock().unwrap();
                if !matches!(guard.stage, Stage::Idle) || (!guard.refresh && Instant::now() < next)
                {
                    continue;
                }
                let Some(s) = guard.account.clone() else {
                    continue;
                };
                guard.refresh = false;
                (guard.api.clone(), s)
            };
            let result = api.sync(&account);
            next = Instant::now() + Duration::from_secs(12);
            let mut state = shared.lock().unwrap();
            if state.account.as_ref().map(|s| &s.id) != Some(&account.id)
                || !matches!(state.stage, Stage::Idle)
            {
                continue;
            }
            state.connected = result.is_ok();
            match result {
                Ok(mail) => {
                    if state.mailbox.devices != mail.devices
                        && store::save(&state.path, &account, &mail.devices).is_err()
                    {
                        state.warning = Some("No se pudo actualizar la lista sin conexión.".into());
                    }
                    state.mailbox = mail;
                }
                Err(e) if e.is::<Expired>() => state.finish(Err(e)),
                Err(_) => {
                    for d in &mut state.mailbox.devices {
                        d.online = false;
                    }
                }
            }
        }
    });
    let weak = Arc::downgrade(&shared);
    thread::spawn(move || {
        while let Some(state) = weak.upgrade() {
            thread::sleep(Duration::from_millis(750));
            let id = state.lock().unwrap().account.as_ref().map(|s| s.id.clone());
            drop(state);
            if let Some(id) = id {
                let _ = net::discover(&id, |peers| {
                    let Some(state) = weak.upgrade() else {
                        return false;
                    };
                    let mut state = state.lock().unwrap();
                    if state.account.as_ref().map(|s| &s.id) != Some(&id) {
                        return false;
                    }
                    state.peers = peers;
                    true
                });
            }
        }
    });
    let weak = Arc::downgrade(&shared);
    thread::spawn(move || {
        let Ok(listener) = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT)) else {
            return;
        };
        if listener.set_nonblocking(true).is_err() {
            return;
        }
        while weak.strong_count() > 0 {
            thread::sleep(Duration::from_millis(180));
            let Ok((mut socket, SocketAddr::V4(addr))) = listener.accept() else {
                continue;
            };
            if !net::local(*addr.ip()) {
                continue;
            }
            let mut from = [0; 32];
            if socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .is_err()
                || socket.read_exact(&mut from).is_err()
            {
                continue;
            }
            let Ok(from) = std::str::from_utf8(&from) else {
                continue;
            };
            let Some(state) = weak.upgrade() else {
                break;
            };
            let (key, label, dir) = {
                let mut guard = state.lock().unwrap();
                if !matches!(guard.stage, Stage::Idle) {
                    continue;
                }
                let Some(s) = guard.account.as_ref() else {
                    continue;
                };
                let Some(d) = guard.mailbox.devices.iter().find(|d| d.id == from) else {
                    continue;
                };
                let result = (s.lan_key(from, &s.id), d.label.clone(), guard.dir.clone());
                guard.stage = Stage::Waiting("Verificando equipo…".into());
                guard.socket = socket.try_clone().ok();
                result
            };
            let mut offered = None;
            let result = net::receive(
                socket,
                &key,
                &dir,
                |info| {
                    offered = Some(info.clone());
                    let (tx, rx) = mpsc::channel();
                    state.lock().unwrap().stage = Stage::Request(label, info.clone(), tx);
                    rx.recv_timeout(net::WAIT).unwrap_or(false)
                },
                |done| {
                    let mut guard = state.lock().unwrap();
                    if let Stage::Transfer(_, _, n) = &mut guard.stage {
                        *n = done;
                    }
                },
                |tmp, name| save_file(&state, tmp, name),
            );
            let mut guard = state.lock().unwrap();
            if offered.is_some() {
                guard.finish(result);
            } else {
                guard.finish(Ok(String::new()));
            }
        }
    });
    shared
}
fn save_file(shared: &Shared, tmp: NamedTempFile, name: &str) -> Result<String> {
    {
        let mut state = shared.lock().unwrap();
        state.socket = None;
        state.stage = Stage::Waiting("Guardando en Descargas…".into());
    }
    save(tmp, name)
}

pub enum Job {
    Auth {
        create: bool,
        user: String,
        password: String,
        label: String,
    },
    Send(Device, Selection, Option<Ipv4Addr>),
    Fetch(Parcel),
    Discard(String),
    Revoke(String),
}
pub fn launch(shared: Shared, job: Job) {
    thread::spawn(move || {
        let result = execute(&shared, job);
        shared.lock().unwrap().finish(result);
    });
}
fn execute(shared: &Shared, job: Job) -> Result<String> {
    let (api, dir, path, session) = {
        let g = shared.lock().unwrap();
        (
            g.api.clone(),
            g.dir.clone(),
            g.path.clone(),
            g.account.clone(),
        )
    };
    if let Job::Auth {
        create,
        user,
        password,
        label,
    } = job
    {
        let pass = zeroize::Zeroizing::new(password);
        let account = api.auth(create, &user, &pass, &label)?;
        let stored = store::save(&path, &account, &[]);
        let mut guard = shared.lock().unwrap();
        guard.account = Some(account);
        guard.connected = true;
        guard.warning = stored
            .err()
            .map(|_| "La sesión solo durará hasta cerrar Cerca.".into());
        return Ok(String::new());
    }
    let s = session.context("Abre tu cuenta")?;
    match job {
        Job::Auth { .. } => unreachable!(),
        Job::Revoke(id) => {
            api.revoke(&s, &id)?;
            let mut g = shared.lock().unwrap();
            if id == s.id {
                g.clear();
            } else {
                g.mailbox.devices.retain(|d| d.id != id);
                g.mailbox.pending.retain(|p| p.sender != id);
                store::save(&path, &s, &g.mailbox.devices)?;
            }
            Ok(String::new())
        }
        Job::Discard(id) => {
            api.remove(&s, &id)?;
            shared
                .lock()
                .unwrap()
                .mailbox
                .pending
                .retain(|p| p.id != id);
            Ok(String::new())
        }
        Job::Fetch(p) => {
            let tmp = api.download(&s, &p, &dir, |n| {
                shared.lock().unwrap().progress(false, &p.info, n)
            })?;
            let msg = save_file(shared, tmp, &p.info.name)?;
            if api.remove(&s, &p.id).is_err() {
                return Ok(format!("{msg}. Aún queda una copia en el buzón."));
            }
            shared
                .lock()
                .unwrap()
                .mailbox
                .pending
                .retain(|m| m.id != p.id);
            Ok(msg)
        }
        Job::Send(d, file, ip) => {
            let msg = if let Some(ip) = ip {
                let mut socket =
                    TcpStream::connect_timeout(&(ip, PORT).into(), Duration::from_secs(6))
                        .context("Sin acceso local. Prueba el envío por Internet.")?;
                socket.write_all(s.id.as_bytes())?;
                {
                    let mut g = shared.lock().unwrap();
                    g.socket = socket.try_clone().ok();
                    g.stage = Stage::Waiting(format!("Esperando a {}…", d.label));
                }
                net::send(
                    socket,
                    &s.lan_key(&s.id, &d.id),
                    &file.path,
                    &file.info.name,
                    |n| {
                        let _ = shared.lock().unwrap().progress(true, &file.info, n);
                    },
                )?;
                format!("{} se guardó en {}.", file.info.name, d.label)
            } else {
                api.upload(&s, &d.id, &file.path, &file.info, |n| {
                    shared.lock().unwrap().progress(true, &file.info, n)
                })?;
                format!(
                    "Disponible para {} durante 24 horas. Abre Cerca allí para descargarlo.",
                    d.label
                )
            };
            shared.lock().unwrap().selection = None;
            Ok(msg)
        }
    }
}
#[cfg(not(target_os = "android"))]
fn save(tmp: NamedTempFile, name: &str) -> Result<String> {
    Ok(format!(
        "Guardado en {}",
        net::publish(tmp, name)?.display()
    ))
}

#[cfg(target_os = "android")]
fn save(tmp: NamedTempFile, name: &str) -> Result<String> {
    let (tx, rx) = mpsc::channel();
    FileDialog::new()
        .set_file_name(name)
        .save_to_downloads(tmp.path(), move |result| {
            let _ = tx.send(result.map(|r| r.is_some()).map_err(|e| format!("{e:?}")));
        })
        .map_err(|e| anyhow!("No se pudo abrir Descargas. {e:?}"))?;
    let saved = rx
        .recv_timeout(Duration::from_secs(290))?
        .map_err(|e| anyhow!(e))?;
    anyhow::ensure!(saved, "No se guardó el archivo");
    Ok(format!("Guardado en Descargas · {name}"))
}

pub fn pick(shared: Shared) {
    let state = shared.clone();
    let result = FileDialog::new()
        .set_title("Selecciona un archivo")
        .pick_file(move |result| {
            let selected = result
                .map_err(|e| anyhow!("No se pudo seleccionar. {e:?}"))
                .and_then(|item| {
                    let Some(item) = item else {
                        return Ok(None);
                    };
                    let local = item
                        .into_local_file()
                        .map_err(|e| anyhow!("No se pudo leer. {e:?}"))?;
                    Selection::from_path(local.path().to_owned(), Some(local)).map(Some)
                });
            let mut guard = state.lock().unwrap();
            match selected {
                Ok(file) => {
                    if file.is_some() {
                        guard.selection = file;
                    }
                    guard.stage = Stage::Idle;
                }
                Err(e) => guard.finish(Err(e)),
            }
        });
    if let Err(e) = result {
        shared
            .lock()
            .unwrap()
            .finish(Err(anyhow!("Selector no disponible. {e:?}")));
    }
}
