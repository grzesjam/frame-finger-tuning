//! Read-only inventory for support logs. Never disable a driver or share paths.
use super::{headset::Event, *};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    io::{Seek, SeekFrom},
    path::Path,
    sync::mpsc::Sender,
};

fn safe(s: &str) -> bool {
    s.len() <= 64
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes().any(|b| b.is_ascii_alphabetic())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
#[cfg(windows)]
fn local_path(s: &str) -> bool {
    s.as_bytes().get(1) == Some(&b':') && Path::new(s).is_absolute()
}
#[cfg(not(windows))]
fn local_path(s: &str) -> bool {
    Path::new(s).is_absolute()
}
// Match user-reported names only as leads. A numeric prefix is a valid
// SteamVR driver name. A directory alone never establishes ownership.
fn hints(text: &str, names: &mut BTreeSet<&'static str>) {
    let compact: String = text
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if compact.contains("bigscreenbeyond") {
        names.insert("BigscreenBeyond");
    }
    if compact.contains("gunstockbuddy") {
        names.insert("GunstockBuddy");
    }
    if compact.contains("00vrinput") {
        names.insert("00vrinput");
    }
}
fn current_owner(raw: &str, pid: u32, recent: bool) -> Option<&str> {
    let mut fields = raw.split_whitespace();
    if pid == 0 || fields.next()?.strip_prefix("pid=")?.parse::<u32>().ok()? != pid {
        return None;
    }
    match fields.next()? {
        "unsupported-layout" => (),
        "ready" if recent => (),
        _ => return None,
    }
    fields
        .find_map(|x| x.strip_prefix("skeleton_owner="))
        .filter(|s| safe(s))
}
fn pair_field(raw: &str, key: &str) -> Option<[u64; 2]> {
    let (_, rest) = raw.split_once(&format!(" {key}["))?;
    let (value, tail) = rest.split_once(']')?;
    if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
        return None;
    }
    let mut parts = value.split(',');
    let a = parts.next()?.trim().parse().ok()?;
    let b = parts.next()?.trim().parse().ok()?;
    parts.next().is_none().then_some([a, b])
}
fn heartbeat_detail(raw: &str, age_ms: u64, current_pid: Option<u32>) -> String {
    let mut parts = raw.split_ascii_whitespace();
    let pid = parts
        .next()
        .and_then(|x| x.strip_prefix("pid="))
        .and_then(|x| x.parse::<u32>().ok());
    let state = parts.next().unwrap_or("missing");
    let running = current_pid.is_some() && pid == current_pid;
    let freshness = if running && age_ms < 1500 {
        "fresh"
    } else if current_pid.is_none() {
        "SteamVR stopped"
    } else if pid != current_pid {
        "different SteamVR process"
    } else {
        "stale"
    };
    let mut out = format!("PC · framecurl_link heartbeat={freshness} age_ms={age_ms}");
    if state == "ready" {
        let field = |key: &str| {
            raw.split_ascii_whitespace()
                .find_map(|s| s.strip_prefix(key))
        };
        if field("driver_build=") == Some(env!("CARGO_PKG_VERSION")) {
            out.push_str(concat!(" driver_build=", env!("CARGO_PKG_VERSION")));
        } else {
            out.push_str(" driver_build=older-or-unknown");
        }
        if let Some(stage) = field("stage=").filter(|s| {
            matches!(
                *s,
                "idle" | "receive" | "property" | "publish" | "cleanup" | "owner"
            )
        }) {
            out.push_str(&format!(" stage={stage}"));
        }
        if let Some(v) = pair_field(raw, "callback_calls=") {
            out.push_str(&format!(" callbacks={v:?}"));
        }
        if let Some(v) = pair_field(raw, "callback_max_us=") {
            out.push_str(&format!(" callback_max_us={v:?}"));
        }
        if let Some(v) = pair_field(raw, "original_max_us=") {
            out.push_str(&format!(" original_max_us={v:?}"));
        }
        for key in [
            "frame_max_us=",
            "property_max_us=",
            "skipped=",
            "entered=",
            "returned=",
            "callback_changed=",
            "stale_udp=",
            "backlog=",
            "frame_calls=",
            "properties=",
            "seen=",
            "packets=",
            "received=",
            "synced=",
        ] {
            if let Some(v) = raw.split_ascii_whitespace().find_map(|x| {
                x.strip_prefix(key).filter(|n| {
                    !n.is_empty() && n.len() <= 12 && n.bytes().all(|b| b.is_ascii_digit())
                })
            }) {
                out.push_str(&format!(" {key}{v}"));
            }
        }
    } else if matches!(
        state,
        "missing"
            | "stopped"
            | "unsupported-api"
            | "unsupported-layout"
            | "socket-error"
            | "missing-context"
            | "stream-busy"
            | "status-error"
            | "port-error"
    ) {
        out.push_str(&format!(" state={state}"));
    }
    out
}
fn watchdog_ms(data: &[u8]) -> Option<u32> {
    let mut found = None;
    for line in String::from_utf8_lossy(data).lines() {
        let Some((_, tail)) = line
            .split_once("Failed Watchdog timeout in thread server_main in framecurl_link after ")
        else {
            continue;
        };
        let Some(token) = tail.split_ascii_whitespace().next() else {
            continue;
        };
        let Ok(seconds) = token.trim_end_matches('.').parse::<f64>() else {
            continue;
        };
        if seconds.is_finite() && seconds > 0. && seconds <= 600. {
            found = Some((seconds * 1000.).round() as u32);
        }
    }
    found
}
fn read_tail(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(limit)))?;
    let mut data = Vec::new();
    Read::by_ref(&mut file).take(limit).read_to_end(&mut data)?;
    Ok(data)
}

fn heartbeat() -> (String, u64, Option<u32>) {
    let (raw, age) = pc_dir()
        .and_then(|root| pc_status::read(&root))
        .unwrap_or_default();
    (raw, age, pc_config::server_pid().ok().flatten())
}
pub fn snapshot_lines() -> Vec<String> {
    let (raw, age, pid) = heartbeat();
    let mut lines = vec![heartbeat_detail(&raw, age, pid)];
    let Ok(path) = local().map(|p| p.join("openvr/openvrpaths.vrpath")) else {
        return lines;
    };
    let Some(cfg) = fs::read(path)
        .ok()
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
    else {
        return lines;
    };
    if let Some(log) = cfg["log"][0].as_str().filter(|s| local_path(s)) {
        for name in ["vrserver.txt", "vrserver.previous.txt"] {
            // Include a normal 10 MiB vrserver rotation. This runs only on
            // the Copy log worker and never forwards raw log content.
            if let Ok(data) = read_tail(&Path::new(log).join(name), 12 * 1024 * 1024) {
                if let Some(ms) = watchdog_ms(&data) {
                    lines.push(format!(
                        "PC · {name} recorded framecurl_link server_main watchdog_ms={ms} (session not verified)"
                    ));
                }
            }
        }
    }
    lines
}
fn pc_inventory() -> io::Result<Value> {
    let config: Value =
        serde_json::from_slice(&fs::read(local()?.join("openvr/openvrpaths.vrpath"))?)?;
    let mut leads = BTreeSet::new();
    if let Some(rt) = config["runtime"][0].as_str().filter(|s| local_path(s)) {
        if let Ok(entries) = fs::read_dir(Path::new(rt).join("drivers")) {
            for entry in entries.flatten().take(256) {
                if entry.file_type().is_ok_and(|k| k.is_dir()) {
                    hints(&entry.file_name().to_string_lossy(), &mut leads);
                }
            }
        }
    }
    let mut registered = BTreeSet::new();
    let mut loaded = BTreeSet::new();
    for p in config["external_drivers"]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
    {
        let Some(path) = p.as_str().filter(|s| local_path(s)) else {
            continue;
        };
        for part in Path::new(path).iter().rev().take(4) {
            hints(&part.to_string_lossy(), &mut leads);
        }
        let manifest = Path::new(path).join("driver.vrdrivermanifest");
        if !manifest
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 65536)
        {
            continue;
        }
        let Ok(data) = fs::read(manifest) else {
            continue;
        };
        let Ok(cfg) = serde_json::from_slice::<Value>(&data) else {
            continue;
        };
        if let Some(name) = cfg["name"]
            .as_str()
            .filter(|s| safe(s) && *s != "framecurl_link")
        {
            registered.insert(name.to_owned());
        }
    }
    if let Some(log) = config["log"][0].as_str().filter(|s| local_path(s)) {
        if let Ok(mut f) = fs::File::open(Path::new(log).join("vrserver.txt")) {
            let mut data = Vec::new();
            let limit = 1024 * 1024;
            let _ = Read::by_ref(&mut f).take(limit).read_to_end(&mut data);
            if let Ok(meta) = f.metadata() {
                if meta.len() > limit
                    && f.seek(SeekFrom::Start(limit.max(meta.len() - limit)))
                        .is_ok()
                {
                    data.push(b'\n');
                    let _ = f.take(limit).read_to_end(&mut data);
                }
            }
            for line in String::from_utf8_lossy(&data).lines() {
                if let Some((_, msg)) = line.split_once("Loaded server driver ") {
                    hints(msg, &mut leads);
                }
                let Some((name, _)) = line
                    .split_once("Loaded server driver ")
                    .and_then(|(_, s)| s.split_once(" (IServerTrackedDeviceProvider_"))
                else {
                    continue;
                };
                if safe(name)
                    && !matches!(
                        name,
                        "framecurl_link"
                            | "vrlink"
                            | "lighthouse"
                            | "oculus"
                            | "htc"
                            | "gamepad"
                            | "null"
                            | "indexcontroller"
                            | "indexhmd"
                            | "frame_controller"
                            | "frame_hmd"
                            | "prism"
                    )
                {
                    loaded.insert(name.to_owned());
                }
            }
        }
    }
    let mut owners = json!({});
    let (raw, age, pid) = heartbeat();
    if let Some(name) = pid.and_then(|p| current_owner(&raw, p, age < 5000)) {
        owners["skeleton"] = name.into();
    }
    Ok(
        json!({"registered":registered,"loaded":loaded,"owners":owners,"hints":leads,
        "telemetry":heartbeat_detail(&raw,age,pid)}),
    )
}
pub fn pc(tx: &Sender<Event>) {
    if let Ok(info) = pc_inventory() {
        report("PC", &info, tx);
        if let Some(text) = info["telemetry"].as_str() {
            let _ = tx.send(Event::Detail(text.to_owned()));
        }
        let _ = tx.send(Event::Detail(format!(
            "PC · external registrations={} logged drivers={} other skeleton callbacks={}",
            info["registered"].as_array().map_or(0, Vec::len),
            info["loaded"].as_array().map_or(0, Vec::len),
            info["owners"].as_object().map_or(0, |x| x.len())
        )));
    } else {
        let _ = tx.send(Event::Step("没有可用的插件记录。"));
    }
}
pub fn report(source: &str, info: &Value, tx: &Sender<Event>) {
    let mut leads = BTreeSet::new();
    for key in ["registered", "loaded", "hints"] {
        for name in info[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| safe(s))
            .take(64)
        {
            hints(name, &mut leads);
        }
    }
    for key in ["button", "scalar", "skeleton"] {
        if let Some(name) = info["owners"][key].as_str().filter(|s| safe(s)) {
            hints(name, &mut leads);
        }
    }
    for name in leads {
        let label = if name == "BigscreenBeyond" {
            "Bigscreen Beyond Utility (#8)"
        } else if name == "GunstockBuddy" {
            "Gunstock Buddy"
        } else {
            "00vrinput…"
        };
        let matches = |names: &str| {
            info[names]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|s| {
                    let mut tags = BTreeSet::new();
                    hints(s, &mut tags);
                    tags.contains(name)
                })
        };
        let evidence = if matches("loaded") {
            "有加载记录"
        } else if matches("registered") {
            "已注册"
        } else {
            "名称匹配"
        };
        let _ = tx.send(Event::Candidate(format!(
            "{source} · {label} ({})",
            language::tr(evidence)
        )));
    }
    for (k, title) in [
        ("registered", "registered"),
        ("loaded", "load recorded in SteamVR log"),
    ] {
        let names = info[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| safe(s))
            .take(24)
            .collect::<Vec<_>>();
        if !names.is_empty() {
            let _ = tx.send(Event::Detail(format!(
                "{source} · {title} (not evidence of conflict): {}",
                names.join(", ")
            )));
        }
    }
    for k in ["button", "scalar", "skeleton"] {
        if let Some(name) = info["owners"][k].as_str().filter(|s| safe(s)) {
            let _ = tx.send(Event::Owner(format!("{source} · {k} → {name}")));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_current_driver_owner_is_reported() {
        let refused = "pid=17 unsupported-layout skeleton_owner=driver_00vrinput.DLL";
        assert_eq!(
            current_owner(refused, 17, false),
            Some("driver_00vrinput.DLL")
        );
        assert_eq!(current_owner(refused, 18, true), None);
        let ok = "pid=17 ready skeleton_owner=driver_smoother.dll";
        assert!(current_owner(ok, 17, true).is_some());
        assert!(current_owner(ok, 17, false).is_none());
        assert!(
            current_owner("pid=17 ready skeleton_owner=C:/private/test.dll", 17, true).is_none()
        );
    }
    #[test]
    fn pc_watchdog_and_timing_diagnostics_are_bounded() {
        let data=b"Failed Watchdog timeout in thread server_main in framecurl_link after 11.717703 seconds. Aborting.\n";
        assert_eq!(watchdog_ms(data), Some(11718));
        let malformed =
            b"Failed Watchdog timeout in thread server_main in framecurl_link after bad\n";
        assert_eq!(
            watchdog_ms(&[malformed.as_slice(), data, malformed].concat()),
            Some(11718)
        );
        assert!(!heartbeat_detail("pid=12 private/path", 0, Some(12)).contains("private"));
        assert!(!heartbeat_detail(
            "pid=12 ready driver_build=private stage=private",
            0,
            Some(12)
        )
        .contains("private"));
        assert_eq!(
            watchdog_ms(b"Watchdog timeout in frame_finger_correction after 11.0 seconds."),
            None
        );
        let ready="pid=12 ready driver_build=1.1.3-alpha devices=[1, 2] active=[true, false] callback_calls=[23, 24] callback_max_us=[100, 2500] original_max_us=[50, 2400] frame_max_us=4000 property_max_us=200 skipped=2 frame_age_ms=0";
        let ready = &ready.replace("1.1.3-alpha", env!("CARGO_PKG_VERSION"));
        let detail = heartbeat_detail(ready, 340, Some(12));
        assert!(
            detail.contains("fresh")
                && detail.contains("callback_max_us=[100, 2500]")
                && detail.contains(concat!("driver_build=", env!("CARGO_PKG_VERSION")))
                && detail.contains("frame_max_us=4000")
        );
        assert!(
            !detail.contains("devices") && !detail.contains("path") && !detail.contains("active")
        );
        assert!(heartbeat_detail(ready, 1800, Some(12)).contains("stale"));
        assert!(heartbeat_detail(ready, 0, None).contains("SteamVR stopped"));
        for bad in [
            "pid=12 ready callback_calls=[1,x]",
            "pid=12 ready callback_calls=[1,2,3]",
        ] {
            assert!(!heartbeat_detail(bad, 1, Some(12)).contains("callbacks="));
        }
    }
    #[test]
    fn beyond_registration_is_a_hint_only() {
        let (tx, rx) = std::sync::mpsc::channel();
        report("PC", &json!({"registered":["bigscreenbeyond"]}), &tx);
        drop(tx);
        let mut events = rx.into_iter();
        assert!(
            matches!(events.next(),Some(Event::Candidate(s)) if s.contains("Bigscreen Beyond Utility"))
        );
        assert!(!events.any(|v| matches!(v, Event::Owner(_))));
    }
    #[test]
    fn numeric_input_driver_is_only_a_lead() {
        assert!(safe("00vrinput_test"));
        assert!(!safe("192.168.1.1"));
        let mut leads = BTreeSet::new();
        hints("Gunstock Buddy/00VRInput_test", &mut leads);
        assert_eq!(leads.len(), 2);
        let (tx, rx) = std::sync::mpsc::channel();
        report(
            "PC",
            &json!({"registered":["00vrinput_test"],"hints":["00vrinput"]}),
            &tx,
        );
        assert!(matches!(rx.try_recv(),Ok(Event::Candidate(s)) if s.contains("00vrinput")));
        assert!(matches!(rx.try_recv(), Ok(Event::Detail(_))));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn only_explicit_callback_evidence_warns() {
        let (tx, rx) = std::sync::mpsc::channel();
        report(
            "Frame",
            &json!({"registered":["third","C:/person/app"],"loaded":["test"],"owners":{"scalar":"driver_abc.so","button":"bad\nname"}}),
            &tx,
        );
        let mut warnings = 0;
        for e in rx.try_iter() {
            match e {
                Event::Owner(s) => {
                    warnings += 1;
                    assert!(s.ends_with("driver_abc.so"));
                }
                Event::Detail(s) => assert!(!s.contains("person")),
                _ => panic!(),
            }
        }
        assert_eq!(warnings, 1);
    }
}
