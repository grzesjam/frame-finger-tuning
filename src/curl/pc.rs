//! PC companion for Steam Link. Operates only as a vrpathreg OpenVR driver.
mod controller;
#[allow(dead_code)]
mod filter;
mod local_packet;
mod pc_status;
#[path = "pair.rs"]
mod routing;
use filter::{valid, Bone, Hand};
use std::{
    ffi::{c_char, c_void, CStr},
    fs,
    path::PathBuf,
    ptr,
    sync::{
        atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*},
        Mutex, OnceLock,
    },
    time::Instant,
};
type P = *mut c_void;
type S = *const c_char;
type Update = unsafe extern "C" fn(P, u64, i32, *const Bone, u32) -> i32;
#[repr(C)]
struct Input005 {
    boolean: usize,
    update_bool: usize,
    scalar: usize,
    update_scalar: usize,
    haptic: usize,
    create_skeleton: usize,
    update_skeleton: AtomicUsize,
}
#[repr(C)]
struct Context {
    get: unsafe extern "C" fn(P, S, *mut i32) -> P,
}

#[repr(C)]
struct Provider {
    init: unsafe extern "C" fn(P, P) -> i32,
    cleanup: unsafe extern "C" fn(P),
    versions: extern "C" fn(P) -> *const S,
    frame: unsafe extern "C" fn(P),
    block: extern "C" fn(P) -> bool,
    enter: extern "C" fn(P),
    leave: extern "C" fn(P),
}

unsafe fn table<'a, T>(p: P) -> &'a T {
    &**p.cast::<*const T>()
}
use std::net::UdpSocket;
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn VirtualProtect(p: P, size: usize, access: u32, previous: *mut u32) -> i32;
    fn VirtualQuery(p: P, info: *mut Page, len: usize) -> usize;
    fn GetModuleHandleW(name: *const u16) -> P;
    fn GetModuleFileNameW(module: P, buf: *mut u16, len: u32) -> u32;
}
#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct Page {
    base: usize,
    allocation: usize,
    original: u32,
    part: u32,
    length: usize,
    state: u32,
    access: u32,
    kind: u32,
}
#[cfg(windows)]
fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("FrameCurlLink")
}
// Matches the installer: the OpenVR per-user config directory on Linux.
#[cfg(not(windows))]
fn dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
        .join("FrameCurlLink")
}
fn report(s: &str) -> bool {
    let root = dir();
    let tmp = root.join("status.tmp");
    fs::write(&tmp, format!("pid={} {s}\n", std::process::id()))
        .and_then(|_| fs::rename(tmp, root.join("status.txt")))
        .is_ok()
}
// Report only the module name of a foreign skeleton callback in this
// process. A module in the chain may still forward input correctly.
#[cfg(windows)]
unsafe fn callback_owner(api: &Input005) -> String {
    let current = api.update_skeleton.load(Acquire);
    if current == 0 || current == pose as *const () as usize {
        return String::new();
    }
    let mut page = Page::default();
    if VirtualQuery(current as P, &mut page, std::mem::size_of::<Page>()) == 0
        || page.allocation == 0
        || page.allocation == GetModuleHandleW(ptr::null()) as usize
    {
        return String::new();
    }
    let mut path = [0u16; 1024];
    let n = GetModuleFileNameW(page.allocation as P, path.as_mut_ptr(), path.len() as u32) as usize;
    if n == 0 || n >= path.len() {
        return String::new();
    }
    let full = String::from_utf16_lossy(&path[..n]);
    let name = full.rsplit(['\\', '/']).next().unwrap_or("");
    if name.len() > 64
        || !name.to_ascii_lowercase().ends_with(".dll")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return String::new();
    }
    format!(" skeleton_owner={name}")
}
static PREV: OnceLock<Update> = OnceLock::new();
static API: AtomicUsize = AtomicUsize::new(0);
static PROPS: AtomicUsize = AtomicUsize::new(0);
static IDS: routing::Pair = routing::Pair::empty();
static TRACE: std::sync::RwLock<Option<std::sync::Arc<pc_status::Live>>> =
    std::sync::RwLock::new(None);
struct Callback(Option<std::sync::Arc<pc_status::Live>>);
impl Callback {
    fn enter() -> Self {
        let live = TRACE.try_read().ok().and_then(|p| p.clone());
        if let Some(p) = &live {
            p.callback(true);
        }
        Self(live)
    }
}
impl Drop for Callback {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            p.callback(false);
        }
    }
}
static SEEN: AtomicU64 = AtomicU64::new(0);
static COUNT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LAST_ID: AtomicU32 = AtomicU32::new(64);
static FRAME_CALLS: AtomicU64 = AtomicU64::new(0);
static FRAME_SKIPPED: AtomicU64 = AtomicU64::new(0);
static OBSERVED: AtomicU64 = AtomicU64::new(0);
const BUILD: &str = match option_env!("FRAME_DRIVER_BUILD") {
    Some(v) => v,
    None => "dev",
};
static MAX_FRAME_US: AtomicU64 = AtomicU64::new(0);
static MAX_PROPERTIES_US: AtomicU64 = AtomicU64::new(0);
static CALLBACKS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static MAX_CALLBACK_US: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static MAX_ORIGINAL_US: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static QUERIES: AtomicU64 = AtomicU64::new(0);
fn update_max(dst: &AtomicU64, value: u64) {
    dst.fetch_max(value, Relaxed);
}
// Only examine devices that actually submit a skeleton. Cache positive and
// negative matches, expire inactive devices and bound each tick to two IDs.
#[derive(Default)]
struct Discovery {
    roles: [u64; 2],
    checked: u64,
    cursor: u32,
    ticks: u32,
}
impl Discovery {
    fn refresh(&mut self, seen: u64, mut query: impl FnMut(u64) -> [u64; 2]) -> [u32; 2] {
        // Recheck immediately after even a single missed observation window.
        let live = seen & !1;
        self.ticks += 1;
        if self.ticks == 42 {
            self.ticks = 0;
            self.checked = 0;
        }
        self.checked &= live;
        // Properties can be missing while a controller is still starting.
        if self.ticks % 4 == 0 {
            self.checked &= self.roles[0] | self.roles[1];
        }
        let mut pending = seen & !self.checked & !1;
        let mut mask = 0;
        for _ in 0..2 {
            if pending == 0 {
                break;
            }
            let id = (pending.rotate_right(self.cursor).trailing_zeros() + self.cursor) % 64;
            self.cursor = (id + 1) % 64;
            mask |= 1 << id;
            pending &= !mask;
        }
        let found = if mask != 0 { query(mask) } else { [0; 2] };
        self.checked |= mask;
        for (hand, role) in self.roles.iter_mut().enumerate() {
            *role = (*role & live & !mask) | (found[hand] & mask);
        }
        self.roles.map(|ids| {
            if ids & seen != 0 {
                (ids & seen).trailing_zeros()
            } else {
                ids.trailing_zeros()
            }
        })
    }
}
struct Source {
    when: Instant,
    mode: u8,
    bones: Hand,
}
// Single writer (RunFrame), concurrent SteamVR readers. Publish into the
// inactive slot so a reader never falls back just because a packet arrived.
struct PoseBuffer {
    current: AtomicUsize,
    slots: [std::sync::RwLock<Option<Source>>; 2],
}
impl PoseBuffer {
    const fn new() -> Self {
        Self {
            current: AtomicUsize::new(2),
            slots: [const { std::sync::RwLock::new(None) }; 2],
        }
    }
    fn publish(&self, next: Option<Source>) {
        if next.is_none() {
            self.current.store(2, Release);
            return;
        }
        let index = usize::from(self.current.load(Acquire) == 0);
        if let Ok(mut slot) = self.slots[index].try_write() {
            *slot = next;
            drop(slot);
            self.current.store(index, Release);
        }
    }
    fn read(&self) -> Option<std::sync::RwLockReadGuard<'_, Option<Source>>> {
        for _ in 0..2 {
            let index = self.current.load(Acquire);
            let Some(slot) = self.slots.get(index) else {
                return None;
            };
            if let Ok(guard) = slot.try_read() {
                if self.current.load(Acquire) == index
                    && guard
                        .as_ref()
                        .is_some_and(|s| s.when.elapsed().as_millis() < 110)
                {
                    return Some(guard);
                }
            }
        }
        None
    }
}
static POSE: [PoseBuffer; 2] = [const { PoseBuffer::new() }; 2];
#[test]
fn publish_while_reading_and_clear() {
    let p = PoseBuffer::new();
    let make = |mode| Source {
        mode,
        when: Instant::now(),
        bones: [Bone {
            pos: [0.; 4],
            q: [1., 0., 0., 0.],
        }; 31],
    };
    p.publish(Some(make(1)));
    let old = p.read().unwrap();
    p.publish(Some(make(2)));
    assert_eq!(p.read().unwrap().as_ref().unwrap().mode, 2);
    assert_eq!(old.as_ref().unwrap().mode, 1);
    p.publish(None);
    assert!(p.read().is_none());
    drop(old);
    let mut expired = make(1);
    expired.when -= std::time::Duration::from_millis(151);
    p.publish(Some(expired));
    assert!(p.read().is_none());
}
// Measure successful calls into SteamVR, independently of the relay tick.
// Unknown (-1) avoids attributing submissions to a newly assigned device.
fn submitted_hz(previous: u64, count: u64, elapsed: std::time::Duration, same_hand: bool) -> f64 {
    if !same_hand || count < previous || elapsed.is_zero() || elapsed.as_secs_f64() > 2. {
        return -1.;
    }
    (count - previous) as f64 / elapsed.as_secs_f64()
}
#[test]
fn submission_frequency_uses_elapsed_time_and_resets() {
    use std::time::Duration;
    let dt = Duration::from_millis(400);
    assert_eq!(submitted_hz(42, 78, dt, true), 90.);
    assert_eq!(submitted_hz(11, 59, dt, true), 120.);
    assert_eq!(submitted_hz(12, 12, dt, true), 0.);
    assert_eq!(submitted_hz(12, 1, dt, true), -1.);
    assert_eq!(submitted_hz(12, 45, dt, false), -1.);
    assert_eq!(submitted_hz(0, 40, Duration::from_secs(3), true), -1.);
}
#[test]
fn discovery_is_bounded_cached_and_expires() {
    let mut d = Discovery::default();
    let mut masks = Vec::new();
    let mut query = |mask: u64| {
        masks.push(mask);
        [mask & 4, mask & 8]
    };
    assert_eq!(d.refresh(4, &mut query), [2, 64]);
    assert_eq!(d.refresh(4, &mut query), [2, 64]);
    assert_eq!(d.refresh(12, &mut query), [2, 3]);
    d.refresh(8, &mut query);
    assert_eq!(d.roles, [0, 8]);
    assert_eq!(d.refresh(12, &mut query), [2, 3]);
    assert_eq!(masks, [4, 8, 4]);
    assert_eq!(d.refresh(1 << 25, |m| [m, 0]), [25, 64]);
    for _ in 0..80 {
        d.refresh(u64::MAX, |m| {
            assert!(m.count_ones() <= 2);
            [0, 0]
        });
    }
    assert_eq!(d.roles, [0, 0]);
}
#[test]
fn reused_index_never_inherits_the_old_role() {
    let mut d = Discovery::default();
    assert_eq!(d.refresh(4, |m| [m, 0]), [2, 64]);
    assert_eq!(d.refresh(0, |_| panic!()), [64, 64]);
    assert_eq!(d.refresh(4, |m| [0, m]), [64, 2]);
}
#[test]
fn busy_stream_skips_frame_without_blocking() {
    let _serial = FRAME_TEST.lock().unwrap();
    let _busy = STREAM.lock().unwrap();
    let before = FRAME_SKIPPED.load(Relaxed);
    unsafe { frame(ptr::null_mut()) };
    assert_eq!(FRAME_SKIPPED.load(Relaxed), before + 1);
}
#[cfg(test)]
static FRAME_TEST: Mutex<()> = Mutex::new(());
#[test]
fn queued_poses_do_not_override_clear_on_resume() {
    let _serial = FRAME_TEST.lock().unwrap();
    let dir = std::env::temp_dir().join(format!("fft-backlog-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    let source = UdpSocket::bind("127.0.0.1:0").unwrap();
    source.connect(socket.local_addr().unwrap()).unwrap();
    let live = std::sync::Arc::new(pc_status::Live::start(&dir, "test").unwrap());
    *STREAM.lock().unwrap() = Some(Stream {
        socket,
        live,
        last_stamp: 0,
        stale: 0,
        backlog: 0,
        discovery: Discovery::default(),
        last: Instant::now(),
        packets: 0,
        mode: 0,
        flags: 0,
        previous: [0; 2],
    });
    let mut buf = [0; 1992];
    buf[..6].copy_from_slice(b"FC01\x0d\x03");
    for chunk in buf[8..].chunks_exact_mut(32) {
        chunk[16..20].copy_from_slice(&1f32.to_le_bytes());
    }
    for _ in 0..16 {
        local_packet::send(&source, &buf, true).unwrap();
    }
    let mut stop = buf;
    stop[4..6].fill(0);
    local_packet::send(&source, &stop, true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(220));
    for _ in 0..2 {
        unsafe {
            frame(ptr::null_mut());
        }
        assert!(POSE.iter().all(|p| p.read().is_none()));
    }
    local_packet::send(&source, &buf, true).unwrap();
    unsafe {
        frame(ptr::null_mut());
    }
    assert!(POSE.iter().all(|p| p.read().is_some()));
    let s = STREAM.lock().unwrap().take().unwrap();
    assert_eq!(s.backlog, 1);
    assert_eq!(s.stale, 17);
    drop(s);
    for p in &POSE {
        p.publish(None);
    }
    fs::remove_file(dir.join("status.live")).unwrap();
    fs::remove_dir(dir).unwrap();
}
struct Stream {
    discovery: Discovery,

    live: std::sync::Arc<pc_status::Live>,
    last_stamp: u64,
    stale: u64,
    backlog: u64,
    socket: UdpSocket,
    last: Instant,
    packets: u64,
    mode: u8,
    flags: u8,
    previous: [u64; 2],
}
static STREAM: Mutex<Option<Stream>> = Mutex::new(None);
unsafe extern "C" fn pose(this: P, h: u64, range: i32, bones: *const Bone, n: u32) -> i32 {
    let Some(&original) = PREV.get() else {
        return 1;
    };
    let _trace = Callback::enter();
    let pass = || original(this, h, range, bones, n);
    if range != 1 || n != 31 || bones.is_null() || !bones.is_aligned() {
        return pass();
    }
    SEEN.fetch_add(1, Relaxed);
    let id = (h >> 32) as u32;
    LAST_ID.store(id, Relaxed);
    if !(1..64).contains(&id) {
        return pass();
    }
    OBSERVED.fetch_or(1u64 << id, Relaxed);
    let Some(s) = IDS.get().iter().position(|&x| x == id) else {
        return pass();
    };
    let Some(lock) = POSE[s].read() else {
        return pass();
    };
    let Some(src) = lock.as_ref() else {
        drop(lock);
        return pass();
    };
    let call_started = Instant::now();
    let mut out = *bones.cast::<Hand>();
    for j in 0..5 {
        let enabled = match j {
            0 => src.mode & 8 != 0,
            1 | 2 => src.mode & 3 != 0,
            _ => src.mode & 4 != 0,
        };
        if enabled {
            let start = if j == 0 { 2 } else { 1 + 5 * j };
            let end = 6 + 5 * j;
            out[start..end].copy_from_slice(&src.bones[start..end]);
            out[26 + j] = src.bones[26 + j];
        }
    }
    drop(lock);
    let original_started = Instant::now();
    let rc = original(this, h, range, out.as_ptr(), n);
    let original_us = original_started.elapsed().as_micros().min(u64::MAX as u128) as u64;
    let callback_us = call_started.elapsed().as_micros().min(u64::MAX as u128) as u64;
    CALLBACKS[s].fetch_add(1, Relaxed);
    update_max(&MAX_ORIGINAL_US[s], original_us);
    update_max(&MAX_CALLBACK_US[s], callback_us);
    if rc == 0 {
        COUNT[s].fetch_add(1, Relaxed);
    }
    rc
}
// The verified SteamVR input table's data slot is the only writable location.
#[cfg(windows)]
unsafe fn connect(api: &Input005, attach: bool) -> bool {
    let field = &api.update_skeleton;
    let slot = ptr::from_ref(field) as P;
    let saved = field.load(Acquire);
    let ours = pose as *const () as usize;
    let mut page = Page::default();
    let mut code = Page::default();
    let owner = GetModuleHandleW(ptr::null()) as usize;
    if VirtualQuery(slot, &mut page, std::mem::size_of::<Page>()) == 0
        || page.allocation != owner
        || page.access != 2
    {
        return false;
    }
    let next = if attach {
        if VirtualQuery(saved as P, &mut code, std::mem::size_of::<Page>()) == 0
            || code.allocation != owner
            || code.access != 32
        {
            return false;
        }
        if PREV
            .set(std::mem::transmute::<usize, Update>(saved))
            .is_err()
        {
            return false;
        }
        ours
    } else {
        if saved != ours {
            return false;
        }
        let Some(&f) = PREV.get() else { return false };
        f as usize
    };
    let mut old = 0;
    if VirtualProtect(slot, 8, 4, &mut old) == 0 {
        return false;
    }
    let ok = field.compare_exchange(saved, next, AcqRel, Acquire).is_ok();
    let mut unused = 0;
    if VirtualProtect(slot, 8, old, &mut unused) == 0 {
        if ok {
            let _ = field.compare_exchange(next, saved, AcqRel, Acquire);
        }
        VirtualProtect(slot, 8, old, &mut unused);
        return false;
    }
    ok
}
#[cfg(not(windows))]
extern "C" {
    fn getpagesize() -> i32;
    fn mprotect(addr: P, len: usize, prot: i32) -> i32;
}
// The mapping must belong to the vrserver executable with exactly these permissions.
#[cfg(not(windows))]
fn owned(maps: &str, exe: &str, p: usize, perms: &str) -> bool {
    maps.lines().any(|l| {
        let mut parts = l.split_whitespace();
        let Some((a, b)) = parts.next().and_then(|s| s.split_once('-')) else {
            return false;
        };
        parts.next() == Some(perms)
            && parts.last() == Some(exe)
            && usize::from_str_radix(a, 16).is_ok_and(|v| p >= v)
            && usize::from_str_radix(b, 16).is_ok_and(|v| p < v)
    })
}
#[cfg(not(windows))]
fn server() -> Option<String> {
    let exe = fs::read_link("/proc/self/exe").ok()?;
    (exe.file_name()? == "vrserver").then(|| exe.to_str().map(String::from))?
}
// File name of the shared object whose code mapping holds p, if it is a
// plain-named library other than the server executable itself.
#[cfg(not(windows))]
fn module_at<'a>(maps: &'a str, exe: &str, p: usize) -> Option<&'a str> {
    let path = maps.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let (a, b) = parts.next()?.split_once('-')?;
        let inside =
            usize::from_str_radix(a, 16).ok()? <= p && p < usize::from_str_radix(b, 16).ok()?;
        if !inside {
            return None;
        }
        // A mapping without a path, or a path with spaces, is never accepted.
        let fields: Vec<&str> = l.split_whitespace().collect();
        Some((fields[1].contains('x') && fields.len() == 6).then(|| fields[5]))
    })??;
    let name = path.rsplit('/').next()?;
    (path.starts_with('/')
        && path != exe
        && name.len() <= 64
        && name.contains(".so")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    .then_some(name)
}
#[cfg(not(windows))]
unsafe fn callback_owner(api: &Input005) -> String {
    let current = api.update_skeleton.load(Acquire);
    if current == 0 || current == pose as *const () as usize {
        return String::new();
    }
    let (Some(exe), Ok(maps)) = (server(), fs::read_to_string("/proc/self/maps")) else {
        return String::new();
    };
    module_at(&maps, &exe, current)
        .map(|name| format!(" skeleton_owner={name}"))
        .unwrap_or_default()
}
#[cfg(not(windows))]
#[test]
fn foreign_callback_module() {
    let exe = "/steam/bin/linux64/vrserver";
    let maps = "1000-2000 r-xp 0 00:00 1 /steam/bin/linux64/vrserver
3000-4000 r--p 0 00:00 2 /drv/bin/linux64/driver_smoother.so
4000-5000 r-xp 0 00:00 2 /drv/bin/linux64/driver_smoother.so
6000-7000 r-xp 0 00:00 0
7000-8000 r-xp 0 00:00 3 /tmp/bad name.so
";
    assert_eq!(module_at(maps, exe, 0x4800), Some("driver_smoother.so"));
    for p in [0x3800, 0x1800, 0x6800, 0x7800, 0x9000] {
        assert_eq!(module_at(maps, exe, p), None);
    }
}
// Same verification as the headset driver: the slot is in vrserver's read-only
// relocated data and the original callback is in vrserver's code.
#[cfg(not(windows))]
unsafe fn connect(api: &Input005, attach: bool) -> bool {
    let field = &api.update_skeleton;
    let addr = ptr::from_ref(field) as usize;
    let size = getpagesize() as usize;
    let (Some(exe), Ok(maps)) = (server(), fs::read_to_string("/proc/self/maps")) else {
        return false;
    };
    if !size.is_power_of_two()
        || !owned(&maps, &exe, addr, "r--p")
        || !owned(&maps, &exe, api.create_skeleton, "r-xp")
    {
        return false;
    }
    let saved = field.load(Acquire);
    let ours = pose as *const () as usize;
    let next = if attach {
        if !owned(&maps, &exe, saved, "r-xp")
            || PREV
                .set(std::mem::transmute::<usize, Update>(saved))
                .is_err()
        {
            return false;
        }
        ours
    } else {
        if saved != ours {
            return false;
        }
        let Some(&f) = PREV.get() else { return false };
        f as usize
    };
    let page = (addr & !(size - 1)) as P;
    if mprotect(page, size, 3) != 0 {
        return false;
    }
    let ok = field.compare_exchange(saved, next, AcqRel, Acquire).is_ok();
    if mprotect(page, size, 1) != 0 {
        if ok {
            let _ = field.compare_exchange(next, saved, AcqRel, Acquire);
        }
        let _ = mprotect(page, size, 1);
        return false;
    }
    ok
}
unsafe extern "C" fn init(_: P, ctx: P) -> i32 {
    if ctx.is_null() {
        report("missing-context");
        return 0;
    }
    let get = |name: &CStr| {
        let mut err = 0;
        let p = (table::<Context>(ctx).get)(ctx, name.as_ptr(), &mut err);
        if err == 0 {
            p
        } else {
            ptr::null_mut()
        }
    };
    let props = get(c"IVRProperties_001");
    let input = get(c"IVRDriverInput_005");
    if props.is_null() || input.is_null() {
        report("unsupported-api");
        return 0;
    }
    let Ok(socket) = UdpSocket::bind("127.0.0.1:0") else {
        report("socket-error");
        return 0;
    };
    if socket.set_nonblocking(true).is_err() {
        report("socket-error");
        return 0;
    }
    let Ok(addr) = socket.local_addr() else {
        report("socket-error");
        return 0;
    };
    let Ok(live) = pc_status::Live::start(
        &dir(),
        &format!("pid={} ready driver_build={BUILD}", std::process::id()),
    ) else {
        report("status-error");
        return 0;
    };
    let live = std::sync::Arc::new(live);
    let api = table::<Input005>(input);
    if !connect(api, true) {
        report(&format!("unsupported-layout{}", callback_owner(api)));
        return 0;
    }
    API.store(ptr::from_ref(api) as usize, Release);
    PROPS.store(props as usize, Release);
    if let Ok(mut stream) = STREAM.try_lock() {
        *stream = Some(Stream {
            socket,
            last_stamp: 0,
            stale: 0,
            backlog: 0,
            live: live.clone(),
            discovery: Discovery::default(),

            last: Instant::now(),
            packets: 0,
            mode: 0,
            flags: 0,
            previous: COUNT.each_ref().map(|v| v.load(Relaxed)),
        });
    } else {
        let _ = connect(api, false);
        API.store(0, Release);
        PROPS.store(0, Release);
        report("stream-busy");
        return 0;
    }
    if let Ok(mut t) = TRACE.try_write() {
        *t = Some(live);
    }
    if fs::write(dir().join("port.txt"), addr.port().to_string()).is_err() {
        cleanup(ptr::null_mut());
        report("port-error");
        return 0;
    }
    if !report(&format!("ready driver_build={BUILD} mapped=1 timed=1")) {
        cleanup(ptr::null_mut());
        report("status-error");
    }
    0
}
unsafe extern "C" fn frame(this: P) {
    let started = Instant::now();

    FRAME_CALLS.fetch_add(1, Relaxed);
    frame_inner(this);
    update_max(
        &MAX_FRAME_US,
        started.elapsed().as_micros().min(u64::MAX as u128) as u64,
    );
}
unsafe fn frame_inner(_: P) {
    let Ok(mut s) = STREAM.try_lock() else {
        FRAME_SKIPPED.fetch_add(1, Relaxed);
        return;
    };
    let Some(s) = s.as_mut() else { return };
    s.live.stage(1);
    let mut buf = [0u8; 2001];
    let mut drained = false;
    let mut newest = None;
    for _ in 0..16 {
        let Ok((n, addr)) = s.socket.recv_from(&mut buf) else {
            drained = true;
            break;
        };
        if !addr.ip().is_loopback()
            || n != 2000
            || &buf[..4] != b"FC01"
            || buf[4] > 14
            || buf[4] & 3 == 3
            || buf[5] > 3
        {
            continue;
        }
        let Some(age) =
            local_packet::accept(&buf[..n], local_packet::clock_us(), &mut s.last_stamp)
        else {
            s.stale += 1;
            continue;
        };
        s.packets += 1;
        newest = Some((buf, Instant::now() - age));
    }
    // A slow render frame may drain several packets. Only publish the newest
    // one and validate bones before taking the short per-hand lock.
    if !drained {
        // A clear can be behind this batch. Never replay a partial backlog.
        s.backlog += 1;
        s.flags = 0;
        for p in &POSE {
            p.publish(None);
        }
    } else if let Some((buf, when)) = newest {
        s.flags = buf[5];
        s.mode = buf[4];
        for (i, p) in POSE.iter().enumerate() {
            let bones = buf
                .as_ptr()
                .add(8 + i * 992)
                .cast::<Hand>()
                .read_unaligned();
            let next = if s.mode != 0 && s.flags & (1 << i) != 0 && valid(&bones) {
                Some(Source {
                    when,
                    mode: s.mode,
                    bones,
                })
            } else {
                None
            };
            p.publish(next);
        }
    }
    if s.last.elapsed().as_millis() < 350 {
        s.live.stage(0);
        return;
    }
    let now = Instant::now();
    let elapsed = now.saturating_duration_since(s.last);
    s.last = now;
    let p = PROPS.load(Acquire) as P;
    if p.is_null() {
        s.live.stage(0);
        return;
    }
    let ids = s.discovery.refresh(OBSERVED.swap(0, Relaxed), |mask| {
        s.live.stage(2);
        let start = Instant::now();
        let roles = controller::candidates(p, mask);
        update_max(&MAX_PROPERTIES_US, start.elapsed().as_micros() as u64);
        QUERIES.fetch_add(mask.count_ones() as u64, Relaxed);
        roles
    });
    s.live.stage(3);
    let counts = COUNT.each_ref().map(|v| v.load(Relaxed));
    let mut submitted = 0u8;
    let mut hz = [-1.; 2];
    let old = IDS.get();
    for j in 0..2 {
        let previous_id = old[j];
        hz[j] = submitted_hz(
            s.previous[j],
            counts[j],
            elapsed,
            previous_id == ids[j] && ids[j] < 64,
        );
        if previous_id != ids[j] {
            POSE[j].publish(None);
        } else if ids[j] < 64 && counts[j] != s.previous[j] {
            submitted |= 1 << j;
        }
    }
    IDS.replace(ids);
    s.previous = counts;
    let active = POSE.each_ref().map(|x| x.read().is_some());
    let received = (active[0] as u8) | ((active[1] as u8) << 1);
    let synced = received & submitted;
    // Resolving a DLL name can take the Windows loader lock. Only resolve
    // during Init, and report subsequent owner changes without a lookup.
    let input = API.load(Acquire) as *const Input005;
    let owner = if input
        .as_ref()
        .is_some_and(|api| api.update_skeleton.load(Acquire) != pose as *const () as usize)
    {
        " callback_changed=1"
    } else {
        ""
    };
    let callback_total = CALLBACKS.each_ref().map(|v| v.load(Relaxed));
    let callback_max = MAX_CALLBACK_US.each_ref().map(|v| v.load(Relaxed));
    let original_max = MAX_ORIGINAL_US.each_ref().map(|v| v.load(Relaxed));
    let status = format!("pid={} ready devices={ids:?} active={active:?} received={received} synced={synced} packets={} mode={} hands={} seen={} id={} submitted={counts:?} left_hz={:.2} right_hz={:.2} driver_build={BUILD} timed=1 stale_udp={} backlog={} frame_calls={} skipped={} frame_max_us={} property_max_us={} properties={} callback_calls={callback_total:?} callback_max_us={callback_max:?} original_max_us={original_max:?}{owner}",
        std::process::id(),s.packets,s.mode,s.flags,SEEN.load(Relaxed),LAST_ID.load(Relaxed),hz[0],hz[1],
        s.stale,s.backlog,FRAME_CALLS.load(Relaxed),FRAME_SKIPPED.load(Relaxed),MAX_FRAME_US.load(Relaxed),MAX_PROPERTIES_US.load(Relaxed),QUERIES.load(Relaxed));
    s.live.publish(&status);
    s.live.stage(0);
}
unsafe extern "C" fn cleanup(_: P) {
    PROPS.store(0, Release);
    IDS.replace([64; 2]);
    if let Ok(mut t) = TRACE.try_write() {
        *t = None;
    }
    let api = API.swap(0, AcqRel) as *const Input005;
    if !api.is_null() {
        let _ = connect(&*api, false);
    }
    OBSERVED.store(0, Relaxed);
    if let Ok(mut s) = STREAM.try_lock() {
        if let Some(s) = s.as_ref() {
            s.live.stage(4);
        }
        *s = None;
        for pose in &POSE {
            pose.publish(None);
        }
    }
    let _ = fs::remove_file(dir().join("port.txt"));
    report("stopped");
}
extern "C" fn block(_: P) -> bool {
    false
}
extern "C" fn noop(_: P) {}
const PROVIDER: &CStr = c"IServerTrackedDeviceProvider_004";
static mut VERSIONS: [S; 3] = [
    c"ITrackedDeviceServerDriver_005".as_ptr(),
    PROVIDER.as_ptr(),
    ptr::null(),
];
extern "C" fn versions(_: P) -> *const S {
    ptr::addr_of!(VERSIONS).cast()
}
static VTABLE: Provider = Provider {
    init,
    cleanup,
    versions,
    frame,
    block,
    enter: noop,
    leave: noop,
};
static INSTANCE: &Provider = &VTABLE;
#[no_mangle]
pub unsafe extern "C" fn HmdDriverFactory(name: S, err: *mut i32) -> P {
    let yes = !name.is_null() && CStr::from_ptr(name) == PROVIDER;
    if !err.is_null() {
        *err = if yes { 0 } else { 105 }
    }
    if yes {
        ptr::addr_of!(INSTANCE) as P
    } else {
        ptr::null_mut()
    }
}
