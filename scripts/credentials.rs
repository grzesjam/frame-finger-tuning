//! Only credentials explicitly saved by this app under the current OS login:
//! Windows Credential Manager, or the Secret Service keyring on Linux.
use std::{io, net::Ipv4Addr};
use zeroize::Zeroizing;
pub type Secret = Zeroizing<String>;
pub fn target(user: &str, ip: Ipv4Addr) -> String {
    format!("FrameFingerTuning/SSH/{user}@{ip}:22")
}
#[cfg(windows)]
pub const UNAVAILABLE: &str = "无法访问 Windows 凭据管理器。";
#[cfg(not(windows))]
pub const UNAVAILABLE: &str = "无法访问系统密钥环（需要 secret-tool 和 Secret Service）。";
#[cfg(windows)]
pub const SAVED: &str = "凭据已保存到当前 Windows 账户。";
#[cfg(not(windows))]
pub const SAVED: &str = "凭据已保存到当前用户的系统密钥环。";
#[cfg(windows)]
pub const SAVE_HINT: &str = "登录成功后仅保存在此 Windows 账户。";
#[cfg(not(windows))]
pub const SAVE_HINT: &str = "登录成功后仅保存在当前用户的系统密钥环。";
#[cfg(windows)]
pub const FORGET_HINT: &str = "仅删除当前地址保存在 Windows 中的 SSH 凭据。";
#[cfg(not(windows))]
pub const FORGET_HINT: &str = "仅删除当前地址保存在系统密钥环中的 SSH 凭据。";
fn unavailable() -> io::Error {
    io::Error::other(UNAVAILABLE)
}
pub struct Entry {
    pub fingerprint: String,
    pub password: Secret,
}
fn entry(fp: &str, password: &str) -> io::Result<Entry> {
    if !fp.starts_with("SHA256:") || password.is_empty() {
        return Err(unavailable());
    }
    Ok(Entry {
        fingerprint: fp.into(),
        password: Zeroizing::new(password.to_owned()),
    })
}
pub use imp::*;
// The fingerprint is pinned with this credential. An address change or a host
// key mismatch never sends the saved password to another endpoint.
#[cfg(windows)]
mod imp {
use super::*;
use std::ptr;
use windows_sys::Win32::Security::Credentials::*;
use zeroize::Zeroize;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
pub fn save(name: &str, user: &str, fingerprint: &str, pw: &str) -> io::Result<()> {
    let mut target = wide(name);
    let mut user = wide(user);
    let mut data = Zeroizing::new(Vec::new());
    data.extend_from_slice(fingerprint.as_bytes());
    data.push(0);
    data.extend_from_slice(pw.as_bytes());
    if data.len() > 2560 || pw.is_empty() || pw.contains('\0') {
        return Err(unavailable());
    }
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlobSize: data.len() as u32,
        CredentialBlob: data.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    if unsafe { CredWriteW(&cred, 0) } == 0 {
        return Err(unavailable());
    }
    Ok(())
}
fn read<T>(name: &str, parse: impl FnOnce(&[u8]) -> io::Result<T>) -> io::Result<Option<T>> {
    let mut c = ptr::null_mut();
    if unsafe { CredReadW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut c) } == 0 {
        if io::Error::last_os_error().raw_os_error() == Some(1168) {
            return Ok(None);
        }
        return Err(unavailable());
    }
    if c.is_null() {
        return Err(unavailable());
    }
    unsafe {
        let result = if (*c).CredentialBlob.is_null() || (*c).CredentialBlobSize > 2560 {
            Err(unavailable())
        } else {
            let bytes = std::slice::from_raw_parts_mut(
                (*c).CredentialBlob,
                (*c).CredentialBlobSize as usize,
            );
            let v = parse(bytes);
            bytes.zeroize();
            v
        };
        CredFree(c.cast());
        result.map(Some)
    }
}
pub fn exists(name: &str) -> bool {
    read(name, |_| Ok(())).ok().flatten().is_some()
}
pub fn load(name: &str) -> io::Result<Option<Entry>> {
    read(name, |bytes| {
        let (fp, password) = std::str::from_utf8(bytes)
            .ok()
            .and_then(|s| s.split_once('\0'))
            .ok_or_else(unavailable)?;
        entry(fp, password)
    })
}
pub fn forget(name: &str) -> io::Result<()> {
    if unsafe { CredDeleteW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
        && io::Error::last_os_error().raw_os_error() != Some(1168)
    {
        return Err(unavailable());
    }
    Ok(())
}
}
#[cfg(not(windows))]
mod imp {
use super::*;
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
};
use zeroize::Zeroize;
const LIMIT: usize = 2560;
// Fixed locations only, so a PATH entry cannot intercept the password.
fn tool() -> Option<&'static Path> {
    [
        "/usr/bin/secret-tool",
        "/bin/secret-tool",
        "/run/current-system/sw/bin/secret-tool",
    ]
    .into_iter()
    .map(Path::new)
    .find(|p| p.is_file())
}
fn command(tool: &Path, action: &str, name: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.arg(action);
    if action == "store" {
        cmd.arg(format!("--label=Frame Finger Tuning {name}"));
    }
    cmd.args(["app", "FrameFingerTuning", "target", name])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}
pub fn save(name: &str, _user: &str, fingerprint: &str, pw: &str) -> io::Result<()> {
    let tool = tool().ok_or_else(unavailable)?;
    // secret-tool reads the whole of a non-terminal stdin as the secret; argv
    // would expose it to other local users through /proc.
    let mut data = Zeroizing::new(Vec::new());
    data.extend_from_slice(fingerprint.as_bytes());
    data.push(b'\n');
    data.extend_from_slice(pw.as_bytes());
    if data.len() > LIMIT
        || pw.is_empty()
        || pw.contains(['\0', '\n'])
        || fingerprint.contains(['\0', '\n'])
    {
        return Err(unavailable());
    }
    let mut child = command(tool, "store", name)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| unavailable())?;
    let wrote = child.stdin.take().map(|mut s| s.write_all(&data));
    let ok = child.wait().map_err(|_| unavailable())?.success();
    if !ok || !matches!(wrote, Some(Ok(()))) {
        return Err(unavailable());
    }
    Ok(())
}
// A missing tool or keyring reads as "nothing saved"; the password is then
// requested normally instead of blocking SSH entirely.
fn lookup(name: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut child = command(tool()?, "lookup", name)
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut out = Zeroizing::new(Vec::new());
    let read = child
        .stdout
        .take()?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut out);
    let ok = child.wait().ok()?.success();
    (ok && read.is_ok() && !out.is_empty() && out.len() <= LIMIT).then_some(out)
}
pub fn exists(name: &str) -> bool {
    lookup(name).is_some()
}
pub fn load(name: &str) -> io::Result<Option<Entry>> {
    let Some(mut bytes) = lookup(name) else {
        return Ok(None);
    };
    let result = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.split_once('\n'))
        .ok_or_else(unavailable)
        .and_then(|(fp, password)| entry(fp, password));
    bytes.zeroize();
    result.map(Some)
}
pub fn forget(name: &str) -> io::Result<()> {
    let Some(tool) = tool() else {
        return Ok(());
    };
    // secret-tool clear also succeeds when nothing matched.
    if !command(tool, "clear", name)
        .status()
        .map_err(|_| unavailable())?
        .success()
    {
        return Err(unavailable());
    }
    Ok(())
}
}
#[cfg(test)]
mod tests {
    use super::*;
    // Touches the real OS store; on Linux it needs an unlocked Secret Service.
    #[test]
    #[cfg_attr(not(windows), ignore)]
    fn store_and_forget() {
        let name = format!(
            "FrameFingerTuning/DisposableTest/{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        assert!(!exists(&name));
        save(&name, "test", "SHA256:sample", "example-only-測試").unwrap();
        let entry = load(&name).unwrap().unwrap();
        forget(&name).unwrap();
        assert_eq!(entry.fingerprint, "SHA256:sample");
        assert!(entry.password.as_str() == "example-only-測試");
        assert!(!exists(&name));
    }
    #[test]
    fn identity() {
        let ip = Ipv4Addr::new(10, 0, 0, 2);
        assert_ne!(target("user", ip), target("other", ip));
        assert_ne!(
            target("user", ip),
            target("user", Ipv4Addr::new(10, 0, 0, 3))
        );
    }
}
