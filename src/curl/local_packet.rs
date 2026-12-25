//! The headset wire format stays unchanged. Only the final Windows
//! loopback hop carries a boot-relative capture time in microseconds.
#![allow(dead_code)]
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceCounter(t: *mut i64) -> i32;
    fn QueryPerformanceFrequency(t: *mut i64) -> i32;
}
#[cfg(not(windows))]
#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}
#[cfg(not(windows))]
extern "C" {
    fn clock_gettime(clock: i32, t: *mut Timespec) -> i32;
}
// CLOCK_MONOTONIC is shared by every process on the machine, like QPC.
#[cfg(not(windows))]
pub fn clock_us() -> u64 {
    let mut t = Timespec { sec: 0, nsec: 0 };
    unsafe {
        clock_gettime(1, &mut t);
    }
    t.sec as u64 * 1_000_000 + t.nsec as u64 / 1000
}
#[cfg(windows)]
pub fn clock_us() -> u64 {
    let (mut ticks, mut freq) = (0, 0);
    unsafe {
        QueryPerformanceFrequency(&mut freq);
        QueryPerformanceCounter(&mut ticks);
    }
    (ticks as u128 * 1_000_000 / freq.max(1) as u128) as u64
}
pub fn supported(root: &std::path::Path) -> bool {
    std::fs::read_to_string(root.join("status.txt"))
        .is_ok_and(|s| s.split_ascii_whitespace().any(|v| v == "timed=1"))
}
pub fn send(
    socket: &std::net::UdpSocket,
    data: &[u8; 1992],
    timed: bool,
) -> std::io::Result<usize> {
    if timed {
        socket.send(&wrap(data))
    } else {
        socket.send(data)
    }
}
pub fn wrap(data: &[u8; 1992]) -> [u8; 2000] {
    let mut packet = [0; 2000];
    packet[..1992].copy_from_slice(data);
    packet[1992..].copy_from_slice(&clock_us().to_le_bytes());
    packet
}
pub fn accept(data: &[u8], now: u64, last: &mut u64) -> Option<std::time::Duration> {
    let ts = u64::from_le_bytes(data.get(1992..)?.try_into().ok()?);
    let age = now.checked_sub(ts)?;
    if ts <= *last || age >= 110_000 {
        return None;
    }
    *last = ts;
    Some(std::time::Duration::from_micros(age))
}
#[test]
fn rejects_replay_and_old_loopback_frames() {
    let mut last = 0;
    let mut p = wrap(&[0; 1992]);
    p[1992..].copy_from_slice(&1000u64.to_le_bytes());
    assert!(accept(&p, 221000, &mut last).is_none());
    assert!(accept(&p, 900, &mut last).is_none());
    assert_eq!(accept(&p, 3000, &mut last).unwrap().as_micros(), 2000);
    assert!(accept(&p, 4000, &mut last).is_none());
}
