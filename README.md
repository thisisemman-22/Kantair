<p align="center">
  <img src="assets/icons/kantair-host-icon.png" alt="Kantair Host icon" width="96" />
  &nbsp;&nbsp;&nbsp;&nbsp;
  <img src="assets/icons/kantair-mic-icon.png" alt="Kantair Mic icon" width="96" />
</p>

<h1 align="center">Kantair</h1>

<p align="center">
  <strong>Open-source, ultra-low-latency wireless karaoke microphone &amp; multi-mic mixer.</strong><br />
  Rooted in Tagalog <em>kanta</em> (sing/song) + <em>air</em>. Designed with <strong>Minimal Spatial Glass</strong>, powered by <strong>Tauri v2</strong> and a shared zero-GC <strong>Rust</strong> audio engine.
</p>

<p align="center">
  <a href="https://github.com/thisisemman-22/Kantair/releases"><strong>Download v0.2.0-beta.1 Pre-Release</strong></a> ·
  <a href="docs/kantair-spec.md">Architecture &amp; Design Spec</a> ·
  <a href="LICENSE">MIT License</a>
</p>

---

## What Kantair Does

Apple Music Sing locks wireless phone-as-a-mic karaoke inside Apple TV + iPhone hardware. **Kantair** brings that experience to everyone:

- **Kantair (Host Mixer)** — Multi-mic vocal mixer outputting via low-latency shared audio (`cpal` / Windows WASAPI) so YouTube, Spotify, or any karaoke app plays alongside live vocals. Includes selectable output routing (speakers/HDMI or virtual cables like **VB-Cable**), Bluetooth high-latency warnings, live SVG **QR pairing + optional 4-digit Room PIN**, live **RTT ms & packet-loss %**, **Jitter Buffer presets** (`Ultra-Low 5 ms` / `Balanced 10 ms` / `Party Wi-Fi 20 ms`), persistent settings, and an **All-in-One Karaoke Stage** (embedded YouTube + local video/audio files).
- **Kantair Mic (Phone Mic)** — Dedicated mobile wireless microphone with **mDNS auto-discovery**, **in-app camera QR scanner**, pairing URI / manual IP connect, **auto-reconnect on Wi-Fi drop**, persistent settings, interactive **Spatial Pulse Orb** Mute / Push-to-Talk, live RTT `ms` readout, VU halo, input gain trim (`-12 dB` to `+18 dB`), and an Android Foreground Microphone Service (`KantairMicService`) so screen lock or reading lyrics doesn't cut audio.
- **Karaoke Essentials DSP** — Lock-free per-channel 100 Hz Butterworth high-pass filter, gentle hysteresis noise gate (cuts idle TV bleed), smooth channel volume/mute, parallel zero-dry-latency Schroeder karaoke reverb, and a soft-knee brickwall master limiter.
- **Dual-Mode UDP Transport** — Uncompressed 48 kHz mono 16-bit PCM (5 ms frames, default) for lowest LAN latency, plus switchable pure-Rust **Opus** (`opus-pure`, `RestrictedLowDelay` + live Packet Loss Concealment on dropped frames) for congested Wi-Fi. Zero C/`libopus` cross-compile friction across Windows, Android, and macOS/iOS.

## Target Latency Budget (5 GHz LAN, Wired/HDMI Speakers)

| Stage | PCM Default | Opus Mode |
| :--- | :---: | :---: |
| Android Capture (`AAudio` / `cpal`) | 5–10 ms | 5–10 ms |
| Frame Pack / Codec Lookahead | 5 ms | 10–15 ms |
| 5 GHz LAN Wi-Fi (UDP) | 2–5 ms | 2–5 ms |
| Adaptive Jitter Buffer | 5–10 ms | 5–10 ms |
| Lock-Free Rust DSP & Mixer | &lt; 1 ms | &lt; 1 ms |
| Windows Playback (`WASAPI` Shared) | 5–10 ms | 5–10 ms |
| **Estimated Total** | **~22–41 ms** | **~27–51 ms** |

> Avoid Bluetooth speakers for live singing — Bluetooth A2DP adds 100–250 ms of extra delay. The Host UI flags Bluetooth endpoints automatically.

## Monorepo Layout

```text
kantair/
├── Cargo.toml                  # Shared Rust workspace
├── package.json                # npm workspaces (packages/*, apps/*)
├── .github/workflows/ci.yml    # Windows CI, Android ARM64 check, macOS core tests
├── assets/icons/               # Spatial Pulse Orb app icons (Host & Mic)
├── crates/
│   ├── kantair-protocol/       # 12-byte UDP packet codec, ControlMessage JSON, pairing URIs
│   └── kantair-core/           # cpal I/O, PCM16 + opus-pure, DSP mixer, mDNS, QR SVG, Host/Mic engines
├── packages/
│   └── kantair-ui/             # Shared Minimal Spatial Glass tokens, SpatialOrb & VuMeter
├── apps/
│   ├── kantair-host/           # Tauri v2 Windows (+ future Android TV) Host Mixer app
│   └── kantair-mic/            # Tauri v2 Android (+ future iOS) Mic app + android-overlay
└── docs/
    └── kantair-spec.md         # Full viability, branding & architecture spec
```

## Quick Start & Local Loopback Test

```powershell
# 1. Install JS workspace dependencies
npm install

# 2. Run all checks & unit/loopback tests (PCM16 + Opus + PIN enforcement)
npm run check

# 3. Launch Host and Mic desktop windows to test live loopback on 127.0.0.1
npm run tauri:host
npm run tauri:mic
```

In **Kantair Mic**, connect to `127.0.0.1` port `47810` (toggle **Send 440 Hz test tone** if testing without a physical mic) and watch the Host channel strip, VU meter, noise gate LED, and master reverb respond live.

### Routing Into OBS / Discord / UltraStar (VB-Cable)

1. Install [VB-Cable](https://vb-audio.com/Cable/) (or another virtual audio driver).
2. In **Kantair Host**, pick **CABLE Input** (badged `[Virtual]`) from the output dropdown.
3. Select **CABLE Output** as your microphone in OBS, Discord, or your karaoke game.

### Android Mic APK & Foreground Service

Custom Android files (`AndroidManifest.xml`, `KantairMicService.kt`, `MainActivity.kt`) are backed up in `apps/kantair-mic/android-overlay/` in case `tauri android init` is re-run.

```powershell
cd apps/kantair-mic
npx tauri android build --apk --target aarch64 --debug
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

## Roadmap

- [x] **Phase 0** — Brand identity, Spatial Pulse Orb icons, design spec, Rust + Tauri v2 monorepo scaffold
- [x] **Phase 1** — Dual-mode PCM16 + pure-Rust Opus engine, `cpal` I/O, TCP/UDP Host & Mic loopback tests
- [x] **Phase 2 (`v0.2.0-beta.1`)** — Complete Beta: Host Mixer & Mic UIs, mDNS + QR SVG + camera QR scanner, live Host RTT sync, jitter presets, Opus PLC, auto-reconnect, settings persistence, Android Foreground Service, Windows & Android release artifacts
- [ ] **Phase 3** — Real-device latency bug fixes & tuning, Android TV Host APK + D-pad focus polish, iOS TestFlight runner

## License

Licensed under the [MIT License](LICENSE).
