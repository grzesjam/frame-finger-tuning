use std::{fs, io, path::PathBuf};
#[cfg(windows)]
use std::{ffi::c_void, ptr};
#[cfg(windows)]
#[repr(C)]
struct Blob {
    n: u32,
    p: *mut u8,
}
#[cfg(windows)]
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        src: *const Blob,
        label: *const u16,
        salt: *const Blob,
        r: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        out: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        src: *const Blob,
        label: *mut *mut u16,
        salt: *const Blob,
        r: *mut c_void,
        prompt: *mut c_void,
        flags: u32,
        out: *mut Blob,
    ) -> i32;
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(b: *mut c_void) -> *mut c_void;
}
#[cfg(windows)]
fn transform(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    if data.len() > 20000 {
        return Err(io::Error::other("pairing too large"));
    }
    let src = Blob {
        n: data.len() as u32,
        p: data.as_ptr() as *mut u8,
    };
    let mut out = Blob {
        n: 0,
        p: ptr::null_mut(),
    };
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &src,
                ptr::null(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                1,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &src,
                ptr::null_mut(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                1,
                &mut out,
            )
        };
        if ok == 0 || out.p.is_null() {
            return Err(io::Error::last_os_error());
        }
        let v = std::slice::from_raw_parts(out.p, out.n as usize).to_vec();
        LocalFree(out.p.cast());
        Ok(v)
    }
}
// Without DPAPI, the pairing is readable only by this account: the directory is
// 0700 and peer.bin is 0600, as with an SSH private key.
#[cfg(not(windows))]
fn transform(data: &[u8], _protect: bool) -> io::Result<Vec<u8>> {
    if data.len() > 20000 {
        return Err(io::Error::other("pairing too large"));
    }
    Ok(data.to_vec())
}
#[cfg(windows)]
pub fn dir() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|v| PathBuf::from(v).join("FrameCurlLink"))
        .ok_or_else(|| io::Error::other("LOCALAPPDATA"))
}
#[cfg(not(windows))]
pub fn dir() -> io::Result<PathBuf> {
    config().map(|v| v.join("FrameCurlLink"))
}
// The OpenVR per-user configuration root, matching the SteamVR runtime.
#[cfg(not(windows))]
pub fn config() -> io::Result<PathBuf> {
    if let Some(v) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        if v.is_absolute() {
            return Ok(v);
        }
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|v| v.is_absolute())
        .map(|v| v.join(".config"))
        .ok_or_else(|| io::Error::other("HOME"))
}
#[cfg(not(windows))]
fn private(p: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o700))
}
#[cfg(windows)]
fn private(_: &std::path::Path) -> io::Result<()> {
    Ok(())
}
#[cfg(not(windows))]
fn write_private(p: &std::path::Path, data: &[u8]) -> io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let _ = fs::remove_file(p);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)?;
    f.write_all(data)?;
    f.sync_all()
}
#[cfg(windows)]
fn write_private(p: &std::path::Path, data: &[u8]) -> io::Result<()> {
    fs::write(p, data)
}
pub fn load() -> io::Result<serde_json::Value> {
    Ok(serde_json::from_slice(&transform(
        &fs::read(dir()?.join("peer.bin"))?,
        false,
    )?)?)
}
pub fn valid_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
#[allow(dead_code)]
pub fn save(v: &serde_json::Value) -> io::Result<()> {
    let p = dir()?;
    fs::create_dir_all(&p)?;
    if !valid_id(v["id"].as_str().unwrap_or(""))
        || !v["key"].as_array().is_some_and(|k| k.len() == 32)
        || !v["cert"].as_array().is_some_and(|a| a.len() > 128)
    {
        return Err(io::Error::other("配对数据不完整"));
    }
    private(&p)?;
    let data = transform(&serde_json::to_vec(v)?, true)?;
    write_private(&p.join("peer.new"), &data)?;
    fs::rename(p.join("peer.new"), p.join("peer.bin"))
}
#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn local_round_trip() {
        let plain = b"disposable test value";
        let c = super::transform(plain, true).unwrap();
        assert_ne!(c, plain);
        assert_eq!(super::transform(&c, false).unwrap(), plain);
    }
    // Without DPAPI the pairing key relies on file permissions alone.
    #[cfg(not(windows))]
    #[test]
    fn private_files() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("frame-pairing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = dir.join("peer.new");
        std::fs::write(&file, b"stale").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        super::private(&dir).unwrap();
        super::write_private(&file, b"secret").unwrap();
        let (d, f) = (std::fs::metadata(&dir).unwrap(), std::fs::metadata(&file).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(d.mode() & 0o777, 0o700);
        assert_eq!(f.mode() & 0o777, 0o600);
    }
}
