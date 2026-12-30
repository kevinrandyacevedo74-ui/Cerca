use super::*;
use std::{fs, net::TcpListener, thread};
use tempfile::tempdir;

fn pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tx = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    (tx, listener.accept().unwrap().0)
}

fn exercise(data: &[u8], key: &[u8; 32], accept: bool) -> bool {
    let source = tempdir().unwrap();
    let dest = tempdir().unwrap();
    let path = source.path().join("foto.jpg");
    fs::write(&path, data).unwrap();
    let (tx, rx) = pair();
    let (sent, received) = thread::scope(|s| {
        let sender = s.spawn(|| send(tx, key, &path, "foto.jpg", |_| {}));
        let result = receive(
            rx,
            &[4; 32],
            dest.path(),
            |offer| {
                assert_eq!(
                    key, &[4; 32],
                    "una clave incorrecta no debe revelar metadatos"
                );
                assert_eq!(offer.size, data.len() as u64);
                accept
            },
            |_| {},
            |tmp, name| Ok(publish(tmp, name)?.display().to_string()),
        );
        (sender.join().unwrap(), result)
    });
    assert_eq!(sent.is_ok(), received.is_ok(), "{sent:?} {received:?}");
    if let Ok(path) = received {
        assert_eq!(fs::read(path).unwrap(), data);
        true
    } else {
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 0);
        false
    }
}

#[test]
fn multiple_frames() {
    assert!(exercise(&vec![234; CHUNK * 3 + 57], &[4; 32], true));
}
#[test]
fn empty() {
    assert!(exercise(b"", &[4; 32], true));
}
#[test]
fn wrong_key() {
    assert!(!exercise(b"private", &[5; 32], true));
}
#[test]
fn rejected() {
    assert!(!exercise(b"private", &[4; 32], false));
}
#[test]
fn bad_names() {
    for name in [
        "..",
        "a/b",
        "C:\\foo",
        "NUL.txt",
        "aux",
        "com1.bat",
        "doc:alt",
        "a.",
        "nul .txt",
        "a\u{202e}exe",
    ] {
        assert!(validate(name).is_err(), "{name}");
    }
    validate("Mi foto • mar 2026.jpg").unwrap();
}
#[test]
fn no_clobber() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), b"original").unwrap();
    let file = NamedTempFile::new_in(dir.path()).unwrap();
    assert_eq!(
        publish(file, "a.txt").unwrap(),
        dir.path().join("a (1).txt")
    );
    assert_eq!(fs::read(dir.path().join("a.txt")).unwrap(), b"original");
}
#[test]
fn interrupted_or_corrupt() {
    for truncate in [false, true] {
        let dir = tempdir().unwrap();
        let (tx, rx) = pair();
        let sender = thread::spawn(move || {
            let mut c = authenticate(tx, &[9; 32], true).unwrap();
            c.send(br#"{"name":"ok.txt","size":4}"#).unwrap();
            assert_eq!(c.read().unwrap(), b"accept");
            c.send(b"abcd").unwrap();
            if !truncate {
                c.send(&[0; 32]).unwrap();
            }
        });
        assert!(receive(
            rx,
            &[9; 32],
            dir.path(),
            |_| true,
            |_| {},
            |_, _| panic!("invalid file saved")
        )
        .is_err());
        sender.join().unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
