//! Per-user state. On Android this path is in internal app-only storage with
//! backup disabled. On Windows also bind the session to the OS login via DPAPI.
use anyhow::Result;
use cerca_core::cloud::{Device, Session};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub fn path(dir: &Path) -> PathBuf {
    #[cfg(target_os = "android")]
    let root = dir.parent().unwrap().to_owned();
    #[cfg(not(target_os = "android"))]
    let root = dirs::data_local_dir()
        .unwrap_or_else(|| dir.to_owned())
        .join("Cerca");
    root.join("session-v2")
}
pub fn save(path: &Path, s: &Session, devices: &[Device]) -> Result<()> {
    let root = path.parent().unwrap();
    fs::create_dir_all(root)?;
    let data = protect(serde_json::to_vec(&(s, devices))?, true)?;
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    file.write_all(&data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
pub fn load(path: &Path) -> Result<(Session, Vec<Device>)> {
    let bytes = protect(fs::read(path)?, false)?;
    let (s, mut devices): (Session, Vec<Device>) = serde_json::from_slice(&bytes)?;
    anyhow::ensure!(s.id.len() == 32, "Identidad no válida");
    for d in &mut devices {
        d.online = false;
    }
    Ok((s, devices))
}
#[cfg(not(windows))]
fn protect(data: Vec<u8>, _: bool) -> Result<Vec<u8>> {
    Ok(data)
}

#[cfg(windows)]
fn protect(mut data: Vec<u8>, encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input remains live for the call. Copy the DPAPI allocation once
    // and release it using LocalFree as required by the Windows API.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}
