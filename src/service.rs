use anyhow::{anyhow, Context, Result};
use cerca_core::{self as net, Offer, Peer, PORT};
use robius_file_picker::{FileDialog, LocalFile};
use std::{
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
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

pub enum Stage {
    Idle,
    Waiting(String),
    Request(Ipv4Addr, Offer, mpsc::Sender<bool>),
    Transfer(bool, Offer, u64),
    Success(String),
    Error(String),
}

pub struct State {
    pub pin: String,
    pub peers: Vec<Peer>,
    pub ips: Vec<Ipv4Addr>,
    pub stage: Stage,
    pub selection: Option<Selection>,
    pub warning: Option<String>,
    pub listening: bool,
    socket: Option<TcpStream>,
}

pub type Shared = Arc<Mutex<State>>;

impl State {
    pub fn can_cancel(&self) -> bool {
        self.socket.is_some()
    }
    pub fn cancel(&mut self) {
        if let Some(stream) = self.socket.take() {
            let _ = stream.shutdown(Shutdown::Both);
            self.stage = Stage::Waiting("Cancelando…".into());
        }
    }

    fn finish(&mut self, result: Result<String>) {
        self.socket = None;
        self.stage = match result {
            Ok(msg) => Stage::Success(msg),
            Err(e) => Stage::Error(format!("{e}")),
        };
    }

    pub fn progress(&mut self, send: bool, info: &Offer, n: u64) {
        if let Stage::Transfer(_, _, done) = &mut self.stage {
            *done = n;
        } else {
            self.stage = Stage::Transfer(send, info.clone(), n);
        }
    }
}

pub fn initial() -> Shared {
    Arc::new(Mutex::new(State {
        pin: net::fresh_pin(),
        peers: vec![],
        ips: net::addresses(),
        stage: Stage::Idle,
        selection: None,
        warning: None,
        socket: None,
        listening: false,
    }))
}

pub fn start(dir: PathBuf, id: u16) -> Shared {
    let shared = initial();
    let weak = Arc::downgrade(&shared);
    thread::spawn(move || {
        if net::discover(id, |peers| {
            let Some(state) = weak.upgrade() else {
                return false;
            };
            let ips = net::addresses();
            let mut guard = state.lock().unwrap();
            guard.peers = peers;
            guard.ips = ips;
            true
        })
        .is_err()
        {
            if let Some(state) = weak.upgrade() {
                state.lock().unwrap().warning = Some("Sin detección automática. Usa la IP.".into());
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
        if let Some(state) = weak.upgrade() {
            state.lock().unwrap().listening = true;
        }
        while weak.strong_count() > 0 {
            thread::sleep(Duration::from_millis(180));
            let Ok((socket, SocketAddr::V4(from))) = listener.accept() else {
                continue;
            };
            if !net::local(*from.ip()) {
                continue;
            }
            let Some(state) = weak.upgrade() else {
                break;
            };
            let pin = {
                let mut guard = state.lock().unwrap();
                if !matches!(guard.stage, Stage::Idle) {
                    continue;
                }
                guard.stage = Stage::Waiting("Verificando la conexión…".into());
                guard.socket = socket.try_clone().ok();
                let old = guard.pin.clone();
                while old == guard.pin {
                    guard.pin = net::fresh_pin();
                }
                old
            };
            let mut offered = false;
            let result = net::receive(
                socket,
                &pin,
                &dir,
                |offer| {
                    let (answer, rx) = mpsc::channel();
                    offered = true;
                    state.lock().unwrap().stage = Stage::Request(*from.ip(), offer.clone(), answer);
                    rx.recv_timeout(net::WAIT).unwrap_or(false)
                },
                |done| {
                    let mut guard = state.lock().unwrap();
                    if let Stage::Transfer(_, _, n) = &mut guard.stage {
                        *n = done;
                    } else if let Stage::Request(_, offer, _) = &guard.stage {
                        guard.stage = Stage::Transfer(false, offer.clone(), done);
                    }
                },
                |tmp, name| {
                    {
                        let mut guard = state.lock().unwrap();
                        guard.socket = None;
                        guard.stage = Stage::Waiting("Guardando en Descargas…".into());
                    }
                    save(tmp, name)
                },
            );
            let mut guard = state.lock().unwrap();
            if !offered {
                guard.socket = None;
                guard.warning = Some("Conexión fallida. Usa el nuevo PIN.".into());
                guard.stage = Stage::Idle;
            } else {
                guard.finish(result);
            }
        }
    });
    shared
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

pub fn send(shared: Shared, ip: Ipv4Addr, pin: String, file: Selection) {
    thread::spawn(move || {
        let result = (|| {
            let socket = TcpStream::connect_timeout(&(ip, PORT).into(), Duration::from_secs(6))
                .context("Equipo inaccesible. Revisa la IP, la Wi-Fi y el firewall.")?;
            {
                let mut guard = shared.lock().unwrap();
                guard.socket = Some(socket.try_clone()?);
                guard.stage = Stage::Waiting(format!("Esperando a {ip}…"));
            }
            net::send(socket, &pin, Path::new(&file.path), &file.info.name, |n| {
                shared.lock().unwrap().progress(true, &file.info, n);
            })?;
            shared.lock().unwrap().selection = None;
            Ok(format!("{} se guardó en {ip}", file.info.name))
        })();
        shared.lock().unwrap().finish(result);
    });
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use std::{fs, time::Instant};

    #[test]
    #[ignore = "opens the production ports on a private IPv4 interface"]
    fn local_service_receives_and_changes_pin() {
        let ip = net::addresses()
            .into_iter()
            .next()
            .expect("private network");
        let dest = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let file = source.path().join("prueba.bin");
        let data = vec![42; 2_000_001];
        fs::write(&file, &data).unwrap();
        let receiver = start(dest.path().to_owned(), 1234);
        let deadline = Instant::now() + Duration::from_secs(15);
        while !receiver.lock().unwrap().listening {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        }
        let pin = receiver.lock().unwrap().pin.clone();
        let sender = initial();
        send(
            sender.clone(),
            ip,
            pin.clone(),
            Selection::from_path(file, None).unwrap(),
        );
        loop {
            assert!(Instant::now() < deadline);
            {
                let mut state = receiver.lock().unwrap();
                match &state.stage {
                    Stage::Request(_, info, reply) => {
                        assert_eq!(info.name, "prueba.bin");
                        reply.send(true).unwrap();
                        state.stage = Stage::Transfer(false, info.clone(), 0);
                    }
                    Stage::Success(_) => {
                        assert_ne!(pin, state.pin);
                        break;
                    }
                    Stage::Error(e) => panic!("{e}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        loop {
            assert!(Instant::now() < deadline);
            match &sender.lock().unwrap().stage {
                Stage::Success(_) => break,
                Stage::Error(e) => panic!("{e}"),
                _ => {}
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(fs::read(dest.path().join("prueba.bin")).unwrap(), data);
    }
}
