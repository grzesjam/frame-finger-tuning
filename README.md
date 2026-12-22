# Frame Finger Tuning

**English** · [简体中文](README.zh.md) · [日本語](README.jp.md)

[Download v1.1.2 for Windows x64](https://github.com/WhitefoxQAQ/frame-finger-tuning/releases/download/v1.1.2/FrameFingerTuning-1.1.2.exe) · [Releases](https://github.com/WhitefoxQAQ/frame-finger-tuning/releases) · [Verify a build](#verify-a-github-actions-build)

[![Public build](https://github.com/WhitefoxQAQ/frame-finger-tuning/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/WhitefoxQAQ/frame-finger-tuning/actions/workflows/build.yml?query=branch%3Amain)

Frame Finger Tuning turns capacitive input from the standard Steam Frame controllers into continuous finger curl. Calibrate all ten fingers inside the headset, then use the same hand poses in supported PCVR games over Steam Link. You can also use the headset on its own.

Forked from [wassan0330/frame-finger-correction](https://github.com/wassan0330/frame-finger-correction). This edition builds on [SgZincanya/frame-finger-tuning at 52939fd](https://github.com/SgZincanya/frame-finger-tuning/tree/52939fdc35733182d1205a64240cadfd9cc5b42d). Independent community software, unaffiliated with Valve. The Windows executable is unsigned.

## What changed in 1.1.2

### Finger tracking
- The trigger and bumper now have separate deadzones and full-touch settings. Turn on **Deadzone + Max** to use both calibrated values for finger spread. Green bars show filtered output.
- Trigger and grip travel lock index and middle finger curl at 20% and release it at 15%. Smoothing now ranges from 0% to 200%, with a 75% default for new installs. Upgrades keep your settings. Small movements are less likely to trigger a fast response.

### Installation and startup
- Reduced device queries and waits during SteamVR startup on the headset. If safe mode has blocked this driver, confirming installation allows one attempt to re-enable it. Startup verification failures trigger rollback. The activity log now includes more detail about timeouts.

Run **FrameFingerTuning-1.1.2.exe** to update both devices. The app asks before installing and restarting SteamVR on the headset. Cancel to leave the installation unchanged. If SteamVR was running on the PC during a driver update, restart it once.

## Finger tracking and sync

**Finger spread** has a separate scope button. Cycle through **All fingers**, **Four fingers** (thumb excluded) and **Index only**. The **Deadzone + Max** button is independent. The bumper and trigger set the direction. The average curl of the four fingers limits the range to about 91% at half grip and 13% at full grip.

**Background mode** keeps tracking active with the overlay and icon hidden. Choose **Quit app → Background** within five seconds, or use the dashboard close button. Launch again to restore the panel. Confirm **Quit app** to stop tracking.

**Sync and diagnostics** show successful SteamVR submissions per second for each hand separately. The receiver reassembles partial frames and holds the last pose through network gaps of up to 150 ms. A disconnect clears the pose. Use **Activity log → Check add-ons** to see registration, load records and input callback owners. Without a headset login, only the PC is checked.

Each of the four fingers uses capacitive input first. Calibration and separation precede smoothing. Only fingers without a sample fall back to SteamVR curl. Zero and steady readings are valid. Thumb tracking is unchanged. Blue shows Valve-normalized readings before local calibration.

In **Fine tuning**, select **Auto** and use **Learn** with your finger lifted, then tap **Max** for each pad and touch only that surface. The green bars show filtered trigger and bumper values after calibration. The header shows final index curl. Enable correction and **Deadzone + Max** next to **Finger spread** to use the calibrated ratio instead of the original ratio.

The PC app checks GitHub for stable releases on launch and offers a download link. Use **Check version** and **Activity log** to review input and plugin diagnostics. A loaded driver alone does not prove a conflict.

![1.1.0 · Finger spread](docs/spread-controls.png)

## What changed in 1.0.0

**Thumb tip** follows the calibrated curl from the thumb rest, stick and button area. Touch Steam to bend the tip further, or View (left) or Menu (right) to straighten it. The effect increases with contact strength.

**Index curl** uses the higher of the trigger and bumper readings before calibration. The default 20% deadzone lets you spread your fingers with a light touch. Automatic calibration uses the higher of 20% and the measured threshold. Fine tuning lets you set a lower value.

**Finger spread** uses their raw proportions. The bumper opens the fingers and the trigger brings them together. Equal or absent contact gives a neutral pose. The optional deadzone and grip response are described above. The spread slider defaults to 50% and 0% disables it.

**Smoothing** applies independently to curl, thumb tip, spatial movement and spread. At 0% it is bypassed. The blue meters and calibration samples stay unfiltered.

The PC app opens with the last paired address. If you saved the SSH login for that address, it verifies the fingerprint and checks the headset version automatically. It retries twice if the headset is offline. Select a new address manually if the IP changes. Reconnecting never installs or restarts a driver.

## What changed in 0.6.0

Use **Upgrade** to update both the headset and PC, including the relay. Restart PC SteamVR if it was running. Your calibration is retained.

The [headset driver](src/curl/relay.rs) now sends fresh hand poses to the paired relay even when SteamVR Dashboard has focus. The PC uses capture timing to reduce jitter. The send rate updates about four times per second. 0 Hz means no valid frames, and a dash means statistics are unavailable.

If OpenVR returns InvalidHandle, the installer tries the headset’s local SteamVR pose file.

The **Smoothing** slider controls filtering and rebound suppression for every mapped finger on both hands. Start at 75%. Move right to reduce rebound on release, or left for faster regrips. At 0% both filters are bypassed. Raw meters and calibration samples remain unfiltered.

Setup works with sleeping controllers and an open dashboard.

The installer reuses valid hand poses. If OpenVR cannot supply all four poses, installation and pairing continue. Leave the headset app running. It retries in the background and switches from native hands to the configured mapping once the driver loads the poses. No reinstall is needed.

If the wait persists, select **Check version** on the PC, then copy the **Activity log**. The latest retry shows the OpenVR interface, affected hand and pose, error code and elapsed time.

**Press stabilization** applies to mapped index and middle fingers. At 20% trigger or grip travel, the corresponding curl target locks at 100%. It releases at 15% or below. Smoothing applies both ways. Button input, blue bars and spread direction stay independent.

## Finger smoothing

Tap or drag **Smoothing** at the bottom of Quick calibration or Fine tuning. The setting applies to both hands and saves on release.

- **0%** bypasses smoothing. Calibration and finger separation still apply. Blue bars show raw readings.
- **75%** is the default for new installations. Slow movements stay smooth. Sustained fast motion gradually increases responsiveness. Upgrades keep your setting.
- **200%** smooths the most and responds more slowly. Move left for less lag.

The headset filters each mapped finger and thumb position before generating the skeleton. Calibration samples, native fingers and the PC relay’s 100 Hz interpolation are unchanged. The [Rust implementation](src/curl/smoothing.rs) uses the One Euro approach inspired by [Roy Controller Finger Smoother](https://github.com/ShigemoriYuuya/roy-controller-finger-smoother/tree/6a57896f0f09611c76be835c1b159e6c5fd28917).

## Install once

1. Install SteamVR on Windows x64 for PCVR. If it has never run, complete its initial setup once so the runtime and configuration paths exist. You can then close it.
2. Connect the PC and Steam Frame to a trusted LAN. Follow [Valve's headset setup guide](https://partner.steamgames.com/doc/steamhardware/steamframe/setup) to enable SSH and set the password for `steamos`.
3. Run the **single EXE** from Releases. Select a headset address or enter its private IPv4 address. Multiple addresses can belong to one headset. Check the address and verify the SSH fingerprint before accepting a new host.
4. Enter the headset password and select **Install**. The button changes to **Upgrade** when both drivers are detected. The installer checks installed components and pairing, updates the headset if necessary, pairs this PC and registers background sync. Headset SteamVR may restart, interrupting a stream. Standalone players can use **Headset only** instead.
5. Launch Steam Link on the headset. Close both dashboards and look for **Both hands synced** on the PC. You can close the PC window. Leave the headset app running and hide its dashboard.

![PC setup and sync status with example addresses](docs/desktop-en.png)

**Linux PC (x86-64).** The same launcher runs natively. Download `FrameFingerTuning-linux-x86_64` from the **Build** workflow artifacts, or build it as described in [Build and test](#build-and-test). See [docs/LINUX.md](docs/LINUX.md) for semi-manual deployment over SSH and for manual removal. Use the GUI or the CLI:

```sh
./FrameFingerTuning          # GUI
./FrameFingerTuning --cli    # menu-driven install and pairing over the system OpenSSH client
```

Files live in `${XDG_CONFIG_HOME:-~/.config}/FrameCurlLink`. Without DPAPI, the pairing key is stored in a `0600` file in a `0700` directory. Save login uses the Secret Service keyring through `secret-tool` (libsecret). The GUI needs X11 or Wayland with `libxkbcommon`. New host fingerprints are confirmed with `zenity` or `kdialog`; without either, the GUI rejects them, so connect once with the CLI. The Linux PC side has not yet been tested against a real SteamVR and Steam Frame.

**Privacy.** Discovery uses local hostname resolution, Steam broadcast history and the last pairing. A suggested address is not proof of identity. Save login is optional and uses Windows Credential Manager for the selected address and host fingerprint. Use **Forget login** to delete it. Pairing uses a separate secret protected with Windows DPAPI. Do not share your installed data folder.

## Calibrate in the headset

On Quick setup or Fine tuning, select **Quit app** and choose **Background** within five seconds — or use the dashboard control bar close button — to hide the panel and its icon while tracking continues. To return, launch the app again. Confirming **Quit app** stops tracking.

| Step | What to do |
| --- | --- |
| Open hand | Release the triggers and lift both thumbs. Prepare for 3 seconds, then hold still for 1.5 seconds. Retry measures only missed fingers on the same page. |
| Grip | Rest your thumbs on the usual controls, index fingers on triggers and middle fingers on grips. Keep ring fingers slightly higher and pinkies lower. Prepare for 2 seconds and hold a comfortable grip for 1.5 seconds. |
| Ring and pinky | The initial deadzone is 25%. Changing it to 10% in Fine tuning gives exactly 10%. Reapply the 25% preset anytime. If the fingers still move together, measure each one separately. |
| Fine tuning | Blue shows raw input. Gray marks the base deadzone, yellow the effective threshold and red full touch. Green shows output. Tap blue to edit the base, or use Max to recalibrate one finger. |

![Headset fine tuning with simulated readings](docs/headset-en.png)

Test a slow half-curl, then lift the thumb and move it between the rest, stick and buttons. Lifting opens the thumb while retaining the last side position until contact resumes. The three displayed zero offsets correspond to −16, −2 and +25 mm, respectively. These are virtual positions. The sensors cannot measure free-space motion.

## How it works

- **Headset input.** The C++ [finger bank](src/correction/frame-finger-bank.hpp) checks live controller identity and captures calibration ranges. During explicit zero calibration, fresh skeletal frames from the same hand can confirm stationary readings even if the scalar value has stopped changing.
- **Pose generation.** [Rust channels](src/curl/channels.rs) normalize each reading once with `clamp((raw − low) / (high − low), 0, 1)`. [Separation](src/curl/separation.rs) reduces leakage into the weaker channel. [Thumb tracking](src/curl/thumb.rs) estimates lateral position from three weighted regions and rotates the thumb root about its local Y axis. [Pose blending](src/curl/poses.rs) uses open and closed OpenVR references.
- **PCVR transport.** The [headset relay](scripts/auto-host.py) accepts a paired PC during a matching Steam Link session. TLS protects the stream. The [receiver](scripts/interpolate.rs) interpolates valid skeletons at a target of 100 Hz with an 18 ms buffer and stops blending across gaps over 75 ms. It holds the last pose for up to 150 ms of network silence and clears it on explicit disconnect. This rate is independent of sensor and game frame rates.
- **Registration.** With SteamVR running, [the installer](scripts/autostart.rs) uses OpenVR Applications. While closed, [offline registration](scripts/pc_config.rs) updates the app manifest list and its auto-launch entry. The driver is registered through SteamVR's `vrpathreg`.

## Compatibility and recovery

The app uses the available OpenVR interfaces and checks the live controller input. It does not compare SteamVR or headset OS versions. The activity log includes the last reported SteamVR version when copied. Updates to internal interfaces may affect tracking. Games that use button gestures or custom avatar bindings may show different hand poses.

- **No hand data?** Wake both controllers, hide the dashboards and check that sync is enabled. In **Activity log**, copy the session summary when reporting a problem. Include SteamVR versions, mode and steps to reproduce. Keep private logs and credentials out of issues.
- **Disable / Enable** keeps pairing and calibration. **Uninstall** removes driver registrations, this PC's pairing and the selected saved login, retaining only this fork’s calibration. It restarts headset SteamVR. Restart PC SteamVR if it was running. Removing the headset driver affects every PC using it.

## Verify a GitHub Actions build

Open a successful [Public build](https://github.com/WhitefoxQAQ/frame-finger-tuning/actions/workflows/build.yml?query=branch%3Amain) on `main`. Sign in to GitHub, download **FrameFingerTuning-Windows-x64** under **Artifacts** and extract the ZIP. The [workflow](.github/workflows/build.yml) builds the headset archive on Linux ARM64, checks its digest on Windows, and tests the single-file installer. Pull requests run tests without creating attestations.

Compare the EXE hash with the run summary and the included SHA-256 file. With [GitHub CLI](https://cli.github.com/) installed and signed in, run these commands in the extracted folder. Adjust the filename for other versions. Check the reported source commit against the run.

```powershell
Get-FileHash .\FrameFingerTuning-1.1.2.exe -Algorithm SHA256
gh attestation verify .\FrameFingerTuning-1.1.2.exe --repo WhitefoxQAQ/frame-finger-tuning --signer-workflow WhitefoxQAQ/frame-finger-tuning/.github/workflows/build.yml --source-ref refs/heads/main --deny-self-hosted-runners
```

The **build-provenance** artifact contains the signed verification bundle for both the EXE and the ARM64 archive. You can keep it with the files for later verification.

The original v1.1.0 Release EXE predates this workflow. Its checksum is separate. [Build attestations](https://github.com/WhitefoxQAQ/frame-finger-tuning/attestations) identify the source and workflow. They do not sign the app for Windows or guarantee malware detection results.

## Build and test

On Linux ARM64, use Rust, a C++17 compiler, Python 3.11+, OpenSSL, Cairo, EGL, OpenGL, pkg-config, binutils and the SteamVR SDK. Set `STEAMVR_ROOT` and `OPENVR_HEADERS` if needed. Run `sh scripts/build-headset.sh` and copy the resulting ARM64 archive to the Windows checkout.

On Windows x64, install Rust MSVC, Visual Studio C++ Build Tools and the Windows SDK. From the repository root run

```powershell
cargo fetch --locked
.\scripts\build-windows.ps1 -HeadsetPackage .\FrameFingerTuning-ARM64.tar.gz
```

The build runs tests and checks the embedded archive. Find the EXE under `build/windows/`. The older bootstrap script targets an upstream release. Use the build scripts above for this fork.

On Linux x86-64, install Rust and Python 3, then run:

```sh
cargo fetch --locked
scripts/build-linux.sh FrameFingerTuning-ARM64.tar.gz
```

Find the launcher under `build/linux/`. The headset archive comes from `build-headset.sh` on ARM64. You can also copy it out of a release EXE of the same version with `python3 scripts/extract-headset-package.py FrameFingerTuning-<version>.exe`.

[`.github/workflows/linux.yml`](.github/workflows/linux.yml) builds the headset archive and the Linux PC package from source and uploads the PC package as the `FrameFingerTuning-linux-x86_64` artifact. Successful runs on `linux-pc-port` publish a `<version>-L<build>` release (e.g. `1.1.0-L3`); the build number restarts at 1 for each Cargo version.

[MIT license](LICENSE) · [Attribution](NOTICE.md) · [OpenVR license](third_party/openvr-driver/LICENSE) · [Third-party notices](scripts/THIRD-PARTY-NOTICES.txt)

### Community contributions in 1.1.0

The headset panel lifecycle and spread controls adapt work by [TheValkyrja](https://github.com/TheValkyrja) in [PR #5](https://github.com/WhitefoxQAQ/frame-finger-tuning/pull/5) and [PR #9](https://github.com/WhitefoxQAQ/frame-finger-tuning/pull/9). The headset restart prompt follows the proposal in [PR #6](https://github.com/WhitefoxQAQ/frame-finger-tuning/pull/6).
