use cerca_core::{
    cloud::{Api, Expired},
    Offer,
};
use std::fs;
use tempfile::tempdir;

#[tokio::test(flavor = "multi_thread")]
async fn remote_delivery_and_isolation() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    let app = cerca_server::app(db).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tokio::task::spawn_blocking(move || {
        let client = Api::new(&origin).unwrap();
        let password = "Prueba temporal 8231";
        let a = client.auth(true, "prueba", password, "PC").unwrap();
        assert!(client.auth(true, "prueba", password, "PC").is_err());
        assert!(client
            .auth(false, "prueba", "wrong password", "Intruso")
            .is_err());
        let b = client.auth(false, "prueba", password, "Huawei").unwrap();
        let c = client.auth(true, "otra", password, "Otro").unwrap();
        // Two independent logins derive matching directional LAN credentials.
        // A different account cannot use them even with the same password.
        assert!(a.lan_key(&a.id, &b.id) == b.lan_key(&a.id, &b.id));
        assert!(a.lan_key(&a.id, &b.id) != c.lan_key(&a.id, &b.id));
        assert_eq!(client.sync(&a).unwrap().devices[0].id, b.id);
        assert!(client.sync(&c).unwrap().devices.is_empty());
        assert!(client.revoke(&c, &b.id).is_err());
        let dir = tempdir().unwrap();
        let path = dir.path().join("foto.jpg");
        for n in [0, 1048623] {
            let data = vec![19; n];
            fs::write(&path, &data).unwrap();
            let info = Offer {
                name: "foto.jpg".into(),
                size: n as u64,
            };
            assert!(client.upload(&c, &b.id, &path, &info, |_| Ok(())).is_err());
            client.upload(&a, &b.id, &path, &info, |_| Ok(())).unwrap();
            assert!(client.sync(&a).unwrap().pending.is_empty());
            let inbox = client.sync(&b).unwrap();
            let parcel = &inbox.pending[0];
            assert_eq!(parcel.info.name, "foto.jpg");
            assert!(client.download(&c, parcel, dir.path(), |_| Ok(())).is_err());
            assert!(client.remove(&c, &parcel.id).is_err());
            let file = client.download(&b, parcel, dir.path(), |_| Ok(())).unwrap();
            assert_eq!(fs::read(file.path()).unwrap(), data);
            client.remove(&b, &parcel.id).unwrap();
            assert!(client.sync(&b).unwrap().pending.is_empty());
        }
        client.revoke(&a, &b.id).unwrap();
        assert!(matches!(client.sync(&b),Err(e) if e.is::<Expired>()));
        assert!(client.sync(&a).unwrap().devices.is_empty());
    })
    .await
    .unwrap();
    server.abort();
}

#[test]
#[ignore = "smoke test against the deployed HTTPS endpoint with an ephemeral account"]
fn hosted_mailbox() -> Result<(), Box<dyn std::error::Error>> {
    use cerca_core::cloud::DEFAULT_SERVER;
    let client = Api::new(DEFAULT_SERVER)?;
    let user = format!("test-{:016x}", rand::random::<u64>());
    let password = hex::encode(rand::random::<[u8; 32]>());
    let a = client.auth(true, &user, &password, "PC")?;
    let b = client.auth(false, &user, &password, "Huawei")?;
    let dir = tempdir()?;
    let path = dir.path().join("prueba.bin");
    let data = vec![0x75; 1_048_699];
    fs::write(&path, &data)?;
    let info = Offer {
        name: "prueba.bin".into(),
        size: data.len() as u64,
    };
    client.upload(&a, &b.id, &path, &info, |_| Ok(()))?;
    let inbox = client.sync(&b)?;
    let parcel = &inbox.pending[0];
    let file = client.download(&b, parcel, dir.path(), |_| Ok(()))?;
    assert_eq!(fs::read(file.path())?, data);
    client.remove(&b, &parcel.id)?;
    client.revoke(&a, &b.id)?;
    client.revoke(&a, &a.id)?;
    Ok(())
}
