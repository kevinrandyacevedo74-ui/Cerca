//! Local channel authenticated with the account key for this pair of devices.
use anyhow::{ensure, Context, Result};
use snow::TransportState;

use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};

const MAX: usize = u16::MAX as usize;
pub const CHUNK: usize = 60 * 1024;
const VERSION: &[u8] = b"cerca/2";

fn put(socket: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    let size = u16::try_from(bytes.len())?;
    socket.write_all(&size.to_be_bytes())?;
    socket.write_all(bytes)?;
    Ok(())
}

fn get<'a>(socket: &mut TcpStream, buf: &'a mut [u8]) -> Result<&'a [u8]> {
    let mut size = [0; 2];
    socket.read_exact(&mut size)?;
    let n = usize::from(u16::from_be_bytes(size));
    ensure!(n > 0 && n <= buf.len(), "Trama inválida");
    socket.read_exact(&mut buf[..n])?;
    Ok(&buf[..n])
}

pub struct Channel {
    socket: TcpStream,
    state: TransportState,
    buf: Vec<u8>,
    plain: Vec<u8>,
}

impl Channel {
    pub fn connect(mut socket: TcpStream, key: &[u8; 32], sender: bool) -> Result<Self> {
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_secs(8)))?;
        socket.set_write_timeout(Some(Duration::from_secs(8)))?;
        let mut buf = vec![0; MAX];
        let mut plain = vec![0; MAX];
        let builder = snow::Builder::new("Noise_NNpsk0_25519_ChaChaPoly_SHA256".parse()?)
            .prologue(VERSION)?
            .psk(0, key)?;
        let mut handshake = if sender {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        while !handshake.is_handshake_finished() {
            if handshake.is_my_turn() {
                let n = handshake.write_message(&[], &mut buf)?;
                put(&mut socket, &buf[..n])?;
            } else {
                let packet = get(&mut socket, &mut buf[..256])?;
                ensure!(
                    handshake.read_message(packet, &mut plain)? == 0,
                    "Inicio inválido"
                );
            }
        }
        let channel = Self {
            socket,
            state: handshake.into_transport_mode()?,
            buf,
            plain,
        };
        channel.timeout(30)?;
        Ok(channel)
    }

    pub fn timeout(&self, seconds: u64) -> Result<()> {
        let time = Some(Duration::from_secs(seconds));
        self.socket.set_read_timeout(time)?;
        self.socket.set_write_timeout(time)?;
        Ok(())
    }

    pub fn send(&mut self, data: &[u8]) -> Result<()> {
        let n = self.state.write_message(data, &mut self.buf)?;
        put(&mut self.socket, &self.buf[..n]).context("Se interrumpió el envío")
    }

    pub fn read(&mut self) -> Result<&[u8]> {
        let data = get(&mut self.socket, &mut self.buf).context("Se interrumpió la conexión")?;
        let n = self.state.read_message(data, &mut self.plain)?;
        Ok(&self.plain[..n])
    }
}
