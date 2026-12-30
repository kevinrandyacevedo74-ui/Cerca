//! Cerca mailbox. TLS is terminated by the hosting provider. File bodies and
//! names arrive encrypted. Only the intended device may fetch each parcel.
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rand::{rngs::OsRng, RngCore};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const BLOCK: i64 = 1024 * 1024;
const MAX: i64 = 100 * BLOCK;
const FULL: i64 = 320 * BLOCK;
const DAY: i64 = 86400;
type Db = Arc<Mutex<Connection>>;
type Result<T> = std::result::Result<T, Error>;
pub struct Error(StatusCode);
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR)
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        self.0.into_response()
    }
}
const INVALID: Error = Error(StatusCode::BAD_REQUEST);
const DENIED: Error = Error(StatusCode::UNAUTHORIZED);
const MISSING: Error = Error(StatusCode::NOT_FOUND);
const QUOTA: Error = Error(StatusCode::INSUFFICIENT_STORAGE);
const BUSY: Error = Error(StatusCode::TOO_MANY_REQUESTS);

fn random(n: usize) -> String {
    let mut b = vec![0; n];
    OsRng.fill_bytes(&mut b);
    hex::encode(b)
}
fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

pub fn app(conn: Connection) -> rusqlite::Result<Router> {
    conn.execute_batch("
 PRAGMA foreign_keys=ON;
 PRAGMA journal_mode=WAL;
 PRAGMA wal_autocheckpoint=512;
 CREATE TABLE IF NOT EXISTS accounts(name TEXT PRIMARY KEY, verifier TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS devices(id TEXT PRIMARY KEY,owner TEXT NOT NULL REFERENCES accounts(name) ON DELETE CASCADE,
 label TEXT NOT NULL, token TEXT UNIQUE NOT NULL, seen INTEGER NOT NULL DEFAULT(unixepoch()));
 CREATE TABLE IF NOT EXISTS inbox(id TEXT PRIMARY KEY, sender TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
 recipient TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE, info TEXT NOT NULL, size INTEGER NOT NULL,
 parts INTEGER NOT NULL DEFAULT 0, total INTEGER NOT NULL, created INTEGER NOT NULL DEFAULT(unixepoch()));
 CREATE TABLE IF NOT EXISTS chunks(parcel TEXT NOT NULL REFERENCES inbox(id) ON DELETE CASCADE,
 part INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY(parcel,part));
 CREATE TABLE IF NOT EXISTS attempts(name TEXT PRIMARY KEY, count INTEGER NOT NULL, until INTEGER NOT NULL);")?;
    let db = Arc::new(Mutex::new(conn));
    let cleanup = db.clone();
    tokio::spawn(async move {
        loop {
            let next = cleanup.clone();
            let _=tokio::task::spawn_blocking(move || {
      let conn=next.lock().unwrap();
      let _=conn.execute("DELETE FROM inbox WHERE created < unixepoch()-? OR (parts<total AND created<unixepoch()-3600)",[DAY]);
      let _=conn.execute("DELETE FROM attempts WHERE until<=unixepoch()",[]);
    }).await;
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
    Ok(Router::new()
        .route("/health", get(|| async { "cerca-v2" }))
        .route("/v1/{action}", post(api))
        .layer(DefaultBodyLimit::max(BLOCK as usize + 40))
        .with_state(db))
}

async fn api(
    State(db): State<Db>,
    Path(action): Path<String>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response> {
    // Bound concurrent request memory and password-hashing work.
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(12);
    let permit = LIMIT.try_acquire().map_err(|_| BUSY)?;
    let mut reply = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        dispatch(db, action, headers, bytes)
    })
    .await
    .map_err(|_| Error(StatusCode::INTERNAL_SERVER_ERROR))??;
    reply
        .headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    Ok(reply)
}
fn limit(c: &Connection, key: &str, max: i64) -> Result<()> {
    let n: i64 = c.query_row(
        "INSERT INTO attempts VALUES(?,1,unixepoch()+60)
 ON CONFLICT(name) DO UPDATE SET count=CASE WHEN until<=unixepoch() THEN 1 ELSE count+1 END,
 until=CASE WHEN until<=unixepoch() THEN unixepoch()+60 ELSE until END RETURNING count",
        [key],
        |r| r.get(0),
    )?;
    if n > max {
        return Err(BUSY);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Login {
    user: String,
    proof: String,
    label: String,
}

fn login(db: Db, signup: bool, b: Login) -> Result<Response> {
    if !(3..=40).contains(&b.user.len())
        || !b
            .user
            .bytes()
            .all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || b"._-".contains(&x))
        || b.label.trim().is_empty()
        || b.label.len() > 48
        || b.label.chars().any(char::is_control)
        || b.proof.len() != 64
        || !b.proof.bytes().all(|x| x.is_ascii_hexdigit())
    {
        return Err(INVALID);
    }
    let previous: Option<String> = {
        let c = db.lock().unwrap();
        limit(&c, "/global", 60)?;
        limit(&c, &b.user, 10)?;
        c.query_row(
            "SELECT verifier FROM accounts WHERE name=?",
            [&b.user],
            |r| r.get(0),
        )
        .optional()?
    };
    static AUTH: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let _permit = AUTH.try_acquire().map_err(|_| BUSY)?;
    let conflict = Error(StatusCode::CONFLICT);
    let verifier = if signup {
        if previous.is_some() {
            return Err(conflict);
        }
        Argon2::default()
            .hash_password(b.proof.as_bytes(), &SaltString::generate(&mut OsRng))
            .map_err(|_| INVALID)?
            .to_string()
    } else {
        let s = previous.ok_or(DENIED)?;
        Argon2::default()
            .verify_password(
                b.proof.as_bytes(),
                &PasswordHash::new(&s).map_err(|_| DENIED)?,
            )
            .map_err(|_| DENIED)?;
        s
    };
    let mut c = db.lock().unwrap();
    let tx = c.transaction()?;
    if signup {
        if tx.query_row("SELECT count(*) FROM accounts", [], |r| r.get::<_, i64>(0))? >= 500 {
            return Err(QUOTA);
        }
        if tx.execute(
            "INSERT OR IGNORE INTO accounts VALUES(?,?)",
            params![b.user, verifier],
        )? != 1
        {
            return Err(conflict);
        }
    } else if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM accounts WHERE name=? AND verifier=?)",
        params![b.user, verifier],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(DENIED);
    }
    if tx.query_row(
        "SELECT count(*) FROM devices WHERE owner=?",
        [&b.user],
        |r| r.get::<_, i64>(0),
    )? >= 32
    {
        return Err(QUOTA);
    }
    let id = random(16);
    let token = random(32);
    tx.execute(
        "INSERT INTO devices(id,owner,label,token) VALUES(?,?,?,?)",
        params![id, b.user, b.label, hash(&token)],
    )?;
    tx.commit()?;
    Ok(Json(json!({"id":id,"token":token})).into_response())
}

fn dispatch(db: Db, action: String, h: HeaderMap, bytes: Bytes) -> Result<Response> {
    let header = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).ok_or(INVALID);
    if action != "put" && bytes.len() > 4096 {
        return Err(INVALID);
    }
    if matches!(action.as_str(), "signup" | "login") {
        return login(
            db,
            action == "signup",
            serde_json::from_slice(&bytes).map_err(|_| INVALID)?,
        );
    }
    let token = header("authorization")?
        .strip_prefix("Bearer ")
        .ok_or(DENIED)?;
    let mut c = db.lock().unwrap();
    let (me, owner): (String, String) = c
        .query_row(
            "SELECT id,owner FROM devices WHERE token=?",
            [hash(token)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or(DENIED)?;
    let id = || header("x-parcel");
    let index = || header("x-index")?.parse::<i64>().map_err(|_| INVALID);
    match action.as_str() {
        "sync" => {
            c.execute(
                "UPDATE devices SET seen=unixepoch() WHERE id=? AND seen<unixepoch()-30",
                [&me],
            )?;
            let mut stmt=c.prepare("SELECT id,label,seen>unixepoch()-75 FROM devices WHERE owner=? AND id!=? ORDER BY label")?;
            let devices=stmt.query_map(params![owner,me],|r|Ok(json!({"id":r.get::<_,String>(0)?,"label":r.get::<_,String>(1)?,"online":r.get::<_,bool>(2)?})))?.collect::<rusqlite::Result<Vec<Value>>>()?;
            let mut stmt=c.prepare("SELECT id,sender,info,size FROM inbox WHERE recipient=? AND parts=total AND created>unixepoch()-? ORDER BY created")?;
            let pending=stmt.query_map(params![me,DAY],|r|Ok(json!({"id":r.get::<_,String>(0)?,"sender":r.get::<_,String>(1)?,"info":r.get::<_,String>(2)?,"size":r.get::<_,i64>(3)?})))?.collect::<rusqlite::Result<Vec<Value>>>()?;
            return Ok(Json(json!({"devices":devices,"pending":pending})).into_response());
        }
        "revoke" => {
            if c.execute(
                "DELETE FROM devices WHERE owner=? AND id=?",
                params![owner, header("x-device")?],
            )? != 1
            {
                return Err(MISSING);
            }
        }
        "begin" => {
            #[derive(Deserialize)]
            struct Start {
                id: String,
                to: String,
                info: String,
                size: i64,
            }
            let b: Start = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
            if !(0..=MAX).contains(&b.size)
                || b.id.len() != 32
                || !b.id.bytes().all(|x| x.is_ascii_hexdigit())
                || b.info.len() > 1536
                || b.info.len() < 80
                || !b.info.bytes().all(|x| x.is_ascii_hexdigit())
            {
                return Err(INVALID);
            }
            if b.to == me
                || !c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM devices WHERE owner=? AND id=?)",
                    params![owner, b.to],
                    |r| r.get::<_, bool>(0),
                )?
            {
                return Err(MISSING);
            }
            let (count,usage):(i64,i64)=c.query_row("SELECT count(*),coalesce(sum(size),0) FROM inbox JOIN devices ON sender=devices.id WHERE owner=?",[owner],|r|Ok((r.get(0)?,r.get(1)?)))?;
            let total: i64 =
                c.query_row("SELECT coalesce(sum(size+4096),0) FROM inbox", [], |r| {
                    r.get(0)
                })?;
            if count >= 20 || usage + b.size > 200 * BLOCK || total + b.size > FULL {
                return Err(QUOTA);
            }
            let parts = ((b.size + BLOCK - 1) / BLOCK).max(1);
            c.execute(
                "INSERT INTO inbox(id,sender,recipient,info,size,total) VALUES(?,?,?,?,?,?)",
                params![b.id, me, b.to, b.info, b.size, parts],
            )?;
        }
        "put" => {
            let i = index()?;
            let tx = c.transaction()?;
            let (parts, total, size): (i64, i64, i64) = tx
                .query_row(
                    "SELECT parts,total,size FROM inbox WHERE id=? AND sender=?",
                    params![id()?, me],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or(MISSING)?;
            if i != parts || i >= total || bytes.len() as i64 != (size - i * BLOCK).min(BLOCK) + 40
            {
                return Err(INVALID);
            }
            tx.execute(
                "INSERT INTO chunks VALUES(?,?,?)",
                params![id()?, i, bytes.as_ref()],
            )?;
            tx.execute("UPDATE inbox SET parts=parts+1 WHERE id=?", [id()?])?;
            tx.commit()?;
        }
        "get" => {
            let data:Vec<u8>=c.query_row("SELECT data FROM chunks JOIN inbox ON parcel=id WHERE recipient=? AND parcel=? AND part=? AND parts=total AND created>unixepoch()-?",params![me,id()?,index()?,DAY],|r|r.get(0)).optional()?.ok_or(MISSING)?;
            return Ok(data.into_response());
        }
        "remove" => {
            if c.execute(
                "DELETE FROM inbox WHERE id=? AND (recipient=? OR sender=?)",
                params![id()?, me, me],
            )? != 1
            {
                return Err(MISSING);
            }
        }
        _ => return Err(MISSING),
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}
