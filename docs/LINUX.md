# Linux PC + Steam Frame: semi-manual deployment and recovery

This guide covers using a **Linux x86-64 PC** for PCVR (Steam Link) with an
SSH session to the Frame that you already have. Standalone use needs only the
headset part.

> The Linux PC side is new and not yet tested against a real SteamVR and Frame.
> Make the backups in step 0 first.

## What goes where

| Where | Component | Location |
| --- | --- | --- |
| Frame | Finger driver, settings panel, dashboard entry | `~/.local/share/frame-finger-release/` (driver registered with `vrpathreg`) |
| Frame | PC sync relay (only after pairing) | `~/.local/share/framecurl-auto/` + user unit `~/.config/systemd/user/framecurl-auto.service` |
| PC | OpenVR driver | `~/.config/FrameCurlLink/framecurl_link/` (registered with `vrpathreg.sh`) |
| PC | Receiver + pairing key | `~/.config/FrameCurlLink/` (`FrameCurlAuto`, `peer.bin`), launched by SteamVR via `framecurl-auto.vrmanifest` |

Nothing is written outside your home directory on either device. Root, `/opt/steamvr` and the
Frame's system image are never modified, so removing the files below always restores the original
state.

## Get the files

Download `FrameFingerTuning-linux-x86_64.tar.gz` from the latest `<version>-L<build>` release
(each successful **Actions → Linux build** run on `linux-pc-port` publishes one). You can also
download the `FrameFingerTuning-linux-x86_64` artifact from the run and `unzip` it first. Then:

```sh
tar -xzf FrameFingerTuning-linux-x86_64.tar.gz
cd FrameFingerTuning-linux-x86_64
sha256sum -c SHA256SUMS.txt
```

The folder contains:

- `FrameFingerTuning`: the GUI/CLI installer. It embeds everything below.
- `FrameFingerTuning-ARM64.tar.gz`: the headset package, built from source.
- `FrameCurlAuto`: the PC receiver.
- `framecurl_link/`: the PC OpenVR driver.

Set two shell variables, used below:

```sh
FRAME=steamos@192.168.1.50   # your headset
FRAME_IP=${FRAME#*@}
```

## 0. Back up (once)

On the **Frame**:

```sh
ssh $FRAME 'cp ~/.config/openvr/openvrpaths.vrpath ~/openvrpaths.vrpath.bak;
  [ -d ~/.local/share/frame-finger-release ] && tar -czf ~/frame-finger-release.bak.tar.gz -C ~/.local/share frame-finger-release;
  ls -l ~/openvrpaths.vrpath.bak ~/frame-finger-release.bak.tar.gz 2>/dev/null'
```

On the **PC**:

```sh
cp ~/.config/openvr/openvrpaths.vrpath ~/openvrpaths.vrpath.bak
```

## 1. Headset

Before you start, SteamVR must be running on the Frame (its normal state) and you must **not** be
streaming over Steam Link.

```sh
scp FrameFingerTuning-ARM64.tar.gz $FRAME:/tmp/
ssh $FRAME
# --- on the Frame ---
mkdir -p ~/frame-finger-package
tar -xzf /tmp/FrameFingerTuning-ARM64.tar.gz -C ~/frame-finger-package
cd ~/frame-finger-package
sh quick.sh install restart   # installs, restarts headset SteamVR and waits until the driver is live
sh quick.sh status            # should list frame_finger_correction
```

Keep `~/frame-finger-package`, because the removal steps use it. `install` without `restart`
applies the change at the next SteamVR start instead. Calibrate in the headset (**Frame Finger
Tuning** in the dashboard) before using PCVR.

## 2. PC

Close PC SteamVR first. Then:

```sh
./FrameFingerTuning --pc-install
```

This copies the driver to `~/.config/FrameCurlLink/framecurl_link` and runs SteamVR's
`vrpathreg.sh adddriver`.

Next, pair with the headset. The pairing script runs on the Frame over your SSH connection. It
starts the relay service there and prints a one-time key, which the PC stores in a `0600` file:

```sh
./FrameFingerTuning --pair-script | ssh -T $FRAME python3 - | ./FrameFingerTuning --pair-in $FRAME_IP
./FrameFingerTuning --auto-state   # expect: registered=true auto=true
```

Pairing also registers `FrameCurlAuto` to start automatically with PC SteamVR.

Then start PC SteamVR and connect with Steam Link on the Frame. Close both dashboards. To check
the link:

```sh
cat ~/.config/FrameCurlLink/status.txt        # written by the PC driver
cat ~/.config/FrameCurlLink/auto-status.txt   # written by the receiver
ssh $FRAME systemctl --user status framecurl-auto.service
```

If you prefer the guided flow, `./FrameFingerTuning` (GUI) or `./FrameFingerTuning --cli` does
the same steps.

### Fully manual PC alternative

Use this if you don't want to run the installer binary for this step:

```sh
STEAMVR=$(python3 -c 'import json,os;print(json.load(open(os.path.expanduser("~/.config/openvr/openvrpaths.vrpath")))["runtime"][0])')
mkdir -p ~/.config/FrameCurlLink
cp -r framecurl_link ~/.config/FrameCurlLink/
"$STEAMVR/bin/vrpathreg.sh" adddriver ~/.config/FrameCurlLink/framecurl_link
```

The receiver and its autostart still need `--pair-in` / `--auto-enable`.

## Removal

Always try **A** first. Use **B** only if A fails.

### A. Normal removal

**PC** (SteamVR closed):

```sh
./FrameFingerTuning --cli          # choose 7 to remove the PC driver, then 10 to unpair the headset
```

**Frame** (SteamVR running, not streaming). This keeps your calibration:

```sh
ssh $FRAME
cd ~/frame-finger-package && python3 -B manage-head.py local-remove
systemctl --user restart steamvr.service
```

### B. Manual removal, step by step

**Frame.** Every step is safe to repeat, and none of them touches system files.

```sh
ssh $FRAME
# 1. Stop and remove the PC sync relay
systemctl --user disable --now framecurl-auto.service
rm -f ~/.config/systemd/user/framecurl-auto.service
systemctl --user daemon-reload
rm -rf ~/.local/share/framecurl-auto

# 2. Unregister the finger driver from SteamVR
/opt/steamvr/bin/linuxarm64/vrpathreg removedriver ~/.local/share/frame-finger-release/frame_finger_correction
/opt/steamvr/bin/linuxarm64/vrpathreg show    # must no longer list frame_finger_correction

# 3. Remove the dashboard entry (needs SteamVR running; harmless to skip)
R=~/.local/share/frame-finger-release
LD_LIBRARY_PATH=/opt/steamvr/bin/linuxarm64 \
  $R/releases/$(python3 -c "import json;print(json.load(open('$R/selection.json'))['current'])")/frame-release-dashboard \
  unregister $R/dashboard.vrmanifest

# 4. Move the files away instead of deleting them (calibration is in state/settings-ui)
mv ~/.local/share/frame-finger-release ~/frame-finger-release.removed
rm -f ~/.local/share/applications/frame-finger-correction.desktop

# 5. Restart SteamVR
systemctl --user restart steamvr.service
```

**PC:**

```sh
STEAMVR=$(python3 -c 'import json,os;print(json.load(open(os.path.expanduser("~/.config/openvr/openvrpaths.vrpath")))["runtime"][0])')
./FrameFingerTuning --auto-disable        # or skip; step 3 removes the receiver anyway
"$STEAMVR/bin/vrpathreg.sh" removedriver ~/.config/FrameCurlLink/framecurl_link
"$STEAMVR/bin/vrpathreg.sh" show          # must no longer list framecurl_link
mv ~/.config/FrameCurlLink ~/FrameCurlLink.removed
# Saved SSH login (only if you used "Save login" in the GUI):
secret-tool clear app FrameFingerTuning target "FrameFingerTuning/SSH/steamos@$FRAME_IP:22"
```

If you skip `--auto-disable`, SteamVR keeps a stale entry for `framecurl-auto.vrmanifest` in
`<openvrpaths config>/appconfig.json`. It is harmless (the file is gone), or you can delete that
line.

### C. SteamVR does not start or crashes after install

The driver is the only component loaded into SteamVR. Use either option:

- **Restore the backup.** Close SteamVR, run
  `cp ~/openvrpaths.vrpath.bak ~/.config/openvr/openvrpaths.vrpath`, then start SteamVR again.
  This works on both the PC and the Frame.
- **Disable the driver only.** In `~/.config/openvr/openvrpaths.vrpath`, remove the
  `.../frame_finger_correction` (Frame) or `.../framecurl_link` (PC) line from
  `external_drivers`.

On the Frame, restart SteamVR afterwards with `systemctl --user restart steamvr.service`. If the
headset display is stuck, a reboot (`systemctl reboot` or a long power-button press) brings it
back. The driver is not loaded once it is unregistered.

### D. Restore a previous headset version

If you backed up in step 0:

```sh
ssh $FRAME 'mv ~/.local/share/frame-finger-release ~/frame-finger-release.failed;
  tar -xzf ~/frame-finger-release.bak.tar.gz -C ~/.local/share;
  cp ~/openvrpaths.vrpath.bak ~/.config/openvr/openvrpaths.vrpath;
  systemctl --user restart steamvr.service'
```

`sh quick.sh rollback` in the package folder does the same for an upgrade, using the installer's
own backup.

## Notes

- **PC Linux requirements:** x86-64 Steam with SteamVR (run at least once); X11 or Wayland with
  `libxkbcommon` for the GUI; `secret-tool` for "Save login" (optional); and `zenity` or
  `kdialog` for GUI host-key prompts (the CLI flow above doesn't need them).
- **Headset build:** CI builds the headset package on Ubuntu 24.04 ARM64 against the OpenVR
  revision pinned in `linux.yml`. The Frame ships newer glibc and libstdc++.
