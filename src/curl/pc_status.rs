//! A single file-backed page. RunFrame only publishes in memory. No worker
//! outlives the DLL, and a crashed vrserver leaves its last stage readable.
#![allow(dead_code)]
use std::{
    ffi::c_void,
    fs,
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicU64, Ordering::*},
    time::SystemTime,
};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(not(windows))]
use std::os::fd::AsRawFd;
type Handle = *mut c_void;
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateFileMappingW(
        file: Handle,
        attrs: Handle,
        protect: u32,
        hi: u32,
        lo: u32,
        name: *const u16,
    ) -> Handle;
    fn MapViewOfFile(mapping: Handle, access: u32, hi: u32, lo: u32, size: usize) -> Handle;
    fn UnmapViewOfFile(view: Handle) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}
#[cfg(not(windows))]
extern "C" {
    fn mmap(addr: Handle, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> Handle;
    fn munmap(addr: Handle, len: usize) -> i32;
}
const WORDS: usize = 128;
#[repr(C)]
struct Page {
    stage: AtomicU64,
    published: AtomicU64,
    entered: AtomicU64,
    returned: AtomicU64,
    slots: [Slot; 2],
}
#[repr(C)]
struct Slot {
    timestamp: AtomicU64,
    text: [AtomicU64; WORDS],
}
const SIZE: usize = std::mem::size_of::<Page>();
pub struct Live(usize);
impl Drop for Live {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            UnmapViewOfFile(self.0 as Handle);
        }
        #[cfg(not(windows))]
        unsafe {
            munmap(self.0 as Handle, SIZE);
        }
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
impl Live {
    fn map(file: &fs::File, write: bool) -> io::Result<Self> {
        if file.metadata()?.len() != SIZE as u64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        #[cfg(not(windows))]
        unsafe {
            // PROT_READ | (PROT_WRITE), MAP_SHARED
            let prot = if write { 3 } else { 1 };
            let view = mmap(std::ptr::null_mut(), SIZE, prot, 1, file.as_raw_fd(), 0);
            if view as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(view as usize))
        }
        #[cfg(windows)]
        unsafe {
            let h = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null_mut(),
                if write { 4 } else { 2 },
                0,
                0,
                std::ptr::null(),
            );
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let view = MapViewOfFile(h, if write { 2 } else { 4 }, 0, 0, SIZE);
            let error = io::Error::last_os_error();
            CloseHandle(h);
            if view.is_null() {
                return Err(error);
            }
            Ok(Self(view as usize))
        }
    }
    fn page(&self) -> &Page {
        // MapViewOfFile and mmap are page aligned, and the view is owned until Drop.
        unsafe { &*(self.0 as *const Page) }
    }
    pub fn start(root: &Path, initial: &str) -> io::Result<Self> {
        let tmp = root.join("status.live.tmp");
        let file = fs::File::options()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&tmp)?;
        file.set_len(SIZE as u64)?;
        let live = Self::map(&file, true)?;
        live.publish(initial);
        fs::rename(tmp, root.join("status.live"))?;
        Ok(live)
    }
    pub fn stage(&self, stage: u64) {
        self.page().stage.store(stage, Release);
    }
    pub fn callback(&self, enter: bool) {
        let p = self.page();
        if enter { &p.entered } else { &p.returned }.fetch_add(1, Relaxed);
    }
    pub fn publish(&self, message: &str) {
        if message.len() >= WORDS * 8 {
            return;
        }
        let p = self.page();
        let mut bytes = [0; WORDS * 8];
        bytes[..message.len()].copy_from_slice(message.as_bytes());
        // Single writer. Leave the published slot untouched until commit.
        let next = p.published.load(Relaxed).wrapping_add(1);
        let slot = &p.slots[next as usize & 1];
        std::sync::atomic::fence(Release);
        for (word, chunk) in slot.text.iter().zip(bytes.chunks_exact(8)) {
            word.store(u64::from_le_bytes(chunk.try_into().unwrap()), Relaxed);
        }
        slot.timestamp.store(now(), Relaxed);
        p.published.store(next, Release);
    }
    fn snapshot(&self, pid: &str) -> Option<(String, u64)> {
        let p = self.page();
        for _ in 0..3 {
            let seq = p.published.load(Acquire);
            let slot = &p.slots[seq as usize & 1];
            let mut bytes = [0; WORDS * 8];
            for (word, chunk) in slot.text.iter().zip(bytes.chunks_exact_mut(8)) {
                chunk.copy_from_slice(&word.load(Relaxed).to_le_bytes());
            }
            let time = slot.timestamp.load(Relaxed);
            std::sync::atomic::fence(Acquire);
            if seq != p.published.load(Relaxed) {
                continue;
            }
            let text = std::str::from_utf8(&bytes).ok()?.trim_end_matches('\0');
            if text.split_whitespace().next()? != pid {
                return None;
            }
            let stage = match p.stage.load(Acquire) {
                0 => "idle",
                1 => "receive",
                2 => "property",
                3 => "publish",
                4 => "cleanup",
                5 => "owner",
                _ => "unknown",
            };
            return Some((
                format!(
                    "{text} stage={stage} entered={} returned={}",
                    p.entered.load(Acquire),
                    p.returned.load(Acquire)
                ),
                now().checked_sub(time).unwrap_or(u64::MAX),
            ));
        }
        None
    }
}
pub fn read(root: &Path) -> io::Result<(String, u64)> {
    let file = fs::File::open(root.join("status.txt"))?;
    let age = file
        .metadata()?
        .modified()?
        .elapsed()
        .map_or(u64::MAX, |v| v.as_millis() as u64);
    let mut stub = String::new();
    file.take(4096).read_to_string(&mut stub)?;
    if stub.split_whitespace().any(|s| s == "mapped=1") {
        let pid = stub.split_whitespace().next().unwrap_or("");
        if let Some(v) = fs::File::open(root.join("status.live"))
            .and_then(|f| Live::map(&f, false))
            .ok()
            .and_then(|m| m.snapshot(pid))
        {
            return Ok(v);
        }
    }
    Ok((stub, age))
}
#[test]
fn interrupted_writer_keeps_diagnostics() {
    // No DLL cleanup or destructor runs in the child. The parent reads
    // the last heartbeat and checks that a subsequent session replaces it.
    const TEST_ROOT: &str = "FFT_TEST_INTERRUPTED_WRITER";
    if let Some(root) = std::env::var_os(TEST_ROOT) {
        let dir = Path::new(&root);
        let live = Live::start(dir, "pid=7 ready driver_build=test").unwrap();
        live.stage(2);
        std::process::exit(23);
    }
    let dir = std::env::temp_dir().join(format!("fft-exit-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let status = dir.join("status.txt");
    fs::write(&status, "pid=7 ready mapped=1").unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("interrupted_writer_keeps_diagnostics")
        .env(TEST_ROOT, &dir)
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(23));
    assert!(read(&dir)
        .unwrap()
        .0
        .contains("driver_build=test stage=property"));
    let next = Live::start(&dir, "pid=8 ready").unwrap();
    fs::write(&status, "pid=8 ready mapped=1").unwrap();
    assert!(read(&dir).unwrap().0.starts_with("pid=8 ready stage=idle"));
    drop(next);
    fs::remove_file(status).unwrap();
    fs::remove_file(dir.join("status.live")).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
fn live_heartbeat_survives_exit_and_ignores_previous_sessions() {
    let dir = std::env::temp_dir().join(format!("fft-snapshot-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let status = dir.join("status.txt");
    fs::write(&status, "pid=7 ready mapped=1").unwrap();
    let live = Live::start(&dir, "pid=7 ready").unwrap();
    live.publish("pid=7 ready devices=[1, 2] synced=3");
    // Simulate a writer stalled halfway through the next slot.
    let page = live.page();
    let inactive = (page.published.load(Acquire) as usize + 1) & 1;
    page.slots[inactive].text[0].store(u64::MAX, Relaxed);
    live.callback(true);
    assert!(read(&dir).unwrap().0.contains("entered=1 returned=0"));
    live.stage(2);
    assert!(read(&dir).unwrap().0.contains("synced=3 stage=property"));
    drop(live);
    assert!(read(&dir).unwrap().0.contains("stage=property"));
    fs::write(&status, "pid=8 ready mapped=1").unwrap();
    assert!(!read(&dir).unwrap().0.contains("synced="));
    fs::write(&status, "pid=8 ready devices=[2, 3]").unwrap();
    assert!(read(&dir).unwrap().0.contains("devices="));
    fs::remove_file(status).unwrap();
    fs::remove_file(dir.join("status.live")).unwrap();
    fs::remove_dir(dir).unwrap();
}
