# Kantair â€” Viability, Brand & Architecture Spec

> **Open-source, ultra-low-latency wireless karaoke microphone & mixer ecosystem.**
> Rooted in the Tagalog word *kanta* (sing/song) + *air*. Two sibling appsâ€”**Kantair** (Host Mixer) and **Kantair Mic** (Phone Mic)â€”built on a shared zero-GC Rust audio engine and Tauri v2 (React + TypeScript).

---

## 1. Executive Summary & Viability Analysis

**Problem Statement:** Apple Music Sing lets an iPhone act as a wireless microphone for Apple TV karaoke, locking casual home karaoke behind Apple hardware and subscriptions. **Kantair** delivers an open-source, cross-platform equivalent where any phone becomes a low-latency wireless mic and any laptop (or future Android TV) becomes a multi-mic vocal mixerâ€”usable alongside YouTube, Spotify, UltraStar, or an optional built-in karaoke player.

### Prior-Art Comparison

| Tool | Open Source | Platforms | Multi-Mic Mixing | Vocal DSP (Reverb/Gate/HPF) | Transport & Typical LAN Latency | Output Routing |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Kantair** *(Planned)* | **MIT** | Win host + Android mic *(iOS / Android TV / macOS / Linux roadmap)* | **Yes** (multi-channel mixer + master limiter) | **Yes** (HPF, gate, reverb/echo, limiter) | Raw UDP â€” dual **PCM** (~22â€“40 ms) / **Opus** (~28â€“48 ms) | **Standalone speakers** (WASAPI shared low-latency) + selectable virtual cable + optional All-in-One player |
| **Apple Music Sing** | No | Apple TV + iPhone only | Limited (ecosystem-locked) | Built-in vocal polish | Proprietary P2P Wi-Fi (AWDL) + CoreAudio (~low tens of ms) | Native TV / HDMI output |
| **AudioRelay** | No (freemium) | Win/macOS/Linux + Android/iOS | No (1-to-1 bridge) | No | Proprietary UDP / USB tether | Virtual mic driver |
| **WO Mic** | No (ad-supported) | Win/Linux + Android/iOS | No (1-to-1 bridge) | No | Wi-Fi (~50â€“200+ ms) / USB (Android only) | Virtual mic driver |
| **QuicMic** | Yes (GPL-3.0) | Browser mic + Desktop | Limited | No | WebTransport (QUIC) | Requires VB-Cable |
| **AirMic** | Yes | Linux/macOS + Phone | No | No | Wi-Fi companion bridge | Virtual audio device |
| **KaraokeNatin** | Yes | PC/TV + Phone remote | Remote control focus | No live mic DSP stack | Local web / remote queue | Browser playback |

**Why Kantair is Viable:** Existing open-source tools either stop at a 1-to-1 virtual mic bridge (forcing manual VB-Cable + DAW setup for reverb and group singing) or handle only remote song queuing. Combining **dual-mode raw UDP transport**, **native low-latency OS audio APIs**, and **built-in multi-mic Karaoke Essentials DSP** inside a single Tauri v2 + Rust stack fills a genuine gap while staying lightweight and contributor-friendly.

### End-to-End Latency Budget (Wired Speakers / HDMI)

Human singers begin perceiving vocal delay around **30â€“50 ms** (with ~10â€“15 ms feeling studio-instant). Keeping Kantair inside the playable karaoke zone requires tight buffering at every hop on a **5 GHz LAN**:

| Pipeline Stage | PCM Default (5 ms frame) | Opus Mode (5â€“10 ms + PLC) | Notes |
| :--- | :---: | :---: | :--- |
| Android Mic Capture (`Oboe` / `AAudio` Low-Latency) | 5â€“10 ms | 5â€“10 ms | HAL-dependent; varies across OEMs |
| Frame Pack / Codec Lookahead | 5 ms | 10â€“15 ms | 240 samples @ 48 kHz PCM vs. Opus lookahead |
| 5 GHz LAN Wi-Fi (UDP) | 2â€“5 ms | 2â€“5 ms | Direct host-to-host; no STUN/TURN/internet |
| Adaptive Jitter Buffer | 5â€“10 ms | 5â€“10 ms | Shrinks on clean Wi-Fi, widens on jitter |
| Rust DSP & Multi-Mic Mixer | < 1 ms | < 1 ms | Lock-free callbacks, zero heap allocs |
| Windows Playback (`WASAPI` `IAudioClient3`) | 5â€“10 ms | 5â€“10 ms | Shared low-latency engine period |
| **Total Mouth-to-Speaker** | **~22â€“41 ms** | **~27â€“51 ms** | **Playable for living-room karaoke** |

> [!WARNING]
> **Bluetooth speakers break live singing.** Typical Bluetooth A2DP adds **100â€“250 ms** on top of the budget above, causing unusable vocal slapback. Kantair must recommend wired speakers, HDMI TV audio (Game/Low-Latency mode), or a 3.5 mm / USB interface in onboarding and host diagnostics.

### Key Technical Risks & Mitigations

| Risk | Impact | Mitigation |
| :--- | :--- | :--- |
| **Acoustic feedback & multi-mic bleed** | Howling speakers and muddy choruses | 100 Hz HPF, per-mic noise gate (silences idle phones), quick Mute/PTT, soft-knee master limiter |
| **Android OEM AAudio variance** | Some budget phones fall back to higher-latency OpenSL ES | Use `oboe` with `PerformanceMode::LowLatency`, expose live measured latency badge, allow buffer presets |
| **Router mDNS / client isolation** | Phones fail to discover Host on guest/mesh Wi-Fi | Pair mDNS with instant **QR code** + manual IP entry fallback |
| **Android TV background audio focus** | Future TV host OS may suspend background music apps | Optional **All-in-One Karaoke Mode** inside Kantair Host keeps music + vocals in one foreground process |
| **Per-device latency skew (duets)** | Older Android paired with newer iPhone sounds slightly doubled | Independent tight jitter buffers per peer; optional per-channel delay trim in future polish |

---

## 2. Brand Identity & Minimal Spatial Glass Design System

### Brand Positioning
- **Name:** **Kantair** (*kanta* â€” Tagalog for *sing/song* + *air* â€” singing wirelessly over the air).
- **Sibling Apps:** **Kantair** (Host / Mixer) and **Kantair Mic** (Phone Transmitter).
- **Visual Personality:** **Minimal Spatial Glass** â€” calm, translucent visionOS-inspired surfaces with adaptive Dark & Light modes, framing Kantair as an open-source counterpart to Apple Music Sing while feeling unmistakably engineered for systems-grade audio.

### Sibling App Icon Concepts â€” *Spatial Pulse Orb*

````carousel
![Kantair Host Icon â€” balanced concentric Air Indigo reception rings](../assets/icons/kantair-host-icon.png)
<!-- slide -->
![Kantair Mic Icon â€” luminous vocal core with outward wireless transmission arcs](../assets/icons/kantair-mic-icon.png)
````

| App | Icon File | Visual Meaning |
| :--- | :--- | :--- |
| **Kantair** *(Host / Mixer)* | [kantair-host-icon.png](file:///../assets/icons/kantair-host-icon.png) | Frosted crystal orb with **3 balanced concentric incoming rings** symbolizing multi-channel vocal mixing and reception. |
| **Kantair Mic** *(Phone Mic)* | [kantair-mic-icon.png](file:///../assets/icons/kantair-mic-icon.png) | Matching orb with a **brighter vocal core and symmetrical outward arcs** symbolizing live wireless transmission. |

### Adaptive Color & Glass Design Tokens

```css
/* Dark Mode (Default â€” Living Room / Dim Stage) */
:root,
[data-theme="dark"] {
  --bg-canvas: #0b0d14;
  --bg-radial-glow: radial-gradient(circle at 50% 0%, rgba(110, 114, 255, 0.14), transparent 55%);
  --surface-glass: rgba(20, 24, 38, 0.62);
  --surface-glass-elevated: rgba(30, 35, 54, 0.72);
  --border-glass: rgba(255, 255, 255, 0.10);
  --border-glass-highlight: rgba(255, 255, 255, 0.18);

  --accent-primary: #6e72ff;      /* Air Indigo */
  --accent-primary-hover: #8184ff;
  --accent-glow: rgba(110, 114, 255, 0.35);

  --text-primary: #f4f6fb;
  --text-secondary: #9aa3b8;
  --text-muted: #677089;

  /* Semantic Audio Meters & Status */
  --vu-nominal: #22c55e;          /* -inf to -6 dBFS */
  --vu-caution: #f59e0b;          /* -6 to -1 dBFS */
  --vu-clip: #ef4444;             /* >= -1 dBFS / clip */

  --glass-blur: blur(24px) saturate(150%);
  --radius-panel: 20px;
  --radius-control: 12px;
  --radius-pill: 9999px;
}

/* Light Mode (Daytime / Minimal Pearl Glass) */
[data-theme="light"] {
  --bg-canvas: #f5f7fb;
  --bg-radial-glow: radial-gradient(circle at 50% 0%, rgba(79, 70, 229, 0.10), transparent 55%);
  --surface-glass: rgba(255, 255, 255, 0.68);
  --surface-glass-elevated: rgba(255, 255, 255, 0.84);
  --border-glass: rgba(15, 23, 42, 0.08);
  --border-glass-highlight: rgba(255, 255, 255, 0.90);

  --accent-primary: #4f46e5;      /* Deep Air Indigo */
  --accent-primary-hover: #4338ca;
  --accent-glow: rgba(79, 70, 229, 0.22);

  --text-primary: #0f172a;
  --text-secondary: #475569;
  --text-muted: #94a3b8;

  --vu-nominal: #16a34a;
  --vu-caution: #d97706;
  --vu-clip: #dc2626;
}
```

### Typography

| Role | Font Family | Style & Usage |
| :--- | :--- | :--- |
| **UI & Headings** | `Inter` *(alt: `Plus Jakarta Sans`)* | Clean geometric hierarchy; tight tracking on headers (`-0.02em`) |
| **Telemetry & Readouts** | `JetBrains Mono` | `font-variant-numeric: tabular-nums` for jitter-free `ms`, `kHz`, `dBFS`, and IP/PIN display |

### Primary UI Surfaces

- **Kantair (Host Mixer):**
  - Top frosted bar: wordmark, mode toggle (**Standalone Mixer** / **All-in-One Karaoke**), output device selector (Speakers/HDMI or Virtual Cable like VB-Cable), **QR & PIN Join** popover, theme toggle, codec switch (`PCM` / `Opus`).
  - Center stage: dynamic grid of **Channel Strip Glass Cards** (one per connected phone) showing singer name, live vertical VU bar, `ms` latency badge, volume fader, Noise Gate threshold indicator, and Mute toggle.
  - Bottom master dock: **Reverb / Echo Wet-Dry** slider, **Master Volume**, limiter activity LED, and quick **Mute All**.
  - Optional **All-in-One** view: embeds a karaoke web/local video stage beside a compact slide-over mixer rail.
- **Kantair Mic (Mobile Transmitter):**
  - Connection status pill at top (host name + live RTT/jitter `ms` badge).
  - Center hero: interactive **Spatial Pulse Orb** acting as the primary **Mute / Push-to-Talk** control, surrounded by a real-time Air Indigo reactive VU ring.
  - Bottom frosted sheet: Mic mode switch (`Open Mic` / `Push-to-Talk`), subtle input **Gain Trim** slider, and Disconnect control.

---

## 3. System Architecture (Tauri v2 + Shared Rust Core)

Two separate **Tauri v2** apps (React + TypeScript frontend) share a single Rust workspace (`kantair-protocol` + `kantair-core`), eliminating FFI bridge codegen layers while keeping all audio and UDP I/O inside zero-GC Rust threads.

```mermaid
flowchart LR
    subgraph Mobile["Kantair Mic (Android / future iOS)"]
        MUI["React + TS UI (Spatial Pulse Orb)"]
        MCAP["Oboe / AAudio Capture (Low Latency)"]
        MCORE["kantair-core (PCM / Opus Encoder)"]
        MUI <-->|"Tauri IPC (gain, PTT, VU)"| MCORE
        MCAP -->|"Lock-free ringbuf"| MCORE
    end

    LAN["5 GHz LAN Wi-Fi (UDP Audio + mDNS)"]

    subgraph Host["Kantair Host (Windows / future Android TV)"]
        HCORE["kantair-core (Jitter Buffer + DSP + Mixer)"]
        HWASAPI["WASAPI Shared Low-Latency (IAudioClient3)"]
        HUI["React + TS UI (Mixer + QR/PIN)"]
        OUT["Speakers / HDMI / VB-Cable"]
        BG["YouTube / Spotify / Optional All-in-One"]

        HCORE -->|"Lock-free ringbuf"| HWASAPI
        HUI <-->|"Tauri IPC (levels, FX, devices)"| HCORE
        HWASAPI --> OUT
        BG -->|"OS Shared Mixer"| OUT
    end

    MCORE -->|"UDP Frames"| LAN
    LAN -->|"UDP Frames"| HCORE
```

### Proposed Monorepo Structure

```text
kantair/
â”œâ”€â”€ Cargo.toml                  # Shared Rust workspace
â”œâ”€â”€ package.json                # Shared JS/TS workspace (pnpm or npm)
â”œâ”€â”€ crates/
â”‚   â”œâ”€â”€ kantair-protocol/       # Wire packet structs, codec flags, discovery URIs
â”‚   â””â”€â”€ kantair-core/           # Audio backends, UDP sockets, jitter buffer, DSP mixer
â”‚       â””â”€â”€ src/
â”‚           â”œâ”€â”€ audio/          # Trait-based IO: wasapi (Win), oboe (Android), cpal (future)
â”‚           â”œâ”€â”€ codec/          # PCM16 passthrough + Opus wrapper (pluggable trait)
â”‚           â”œâ”€â”€ dsp/            # HPF, noise gate, reverb/echo, soft-knee limiter
â”‚           â”œâ”€â”€ net/            # UDP TX/RX, mDNS advertiser/browser, PIN handshake
â”‚           â””â”€â”€ mixer/          # Lock-free multi-channel bus & telemetry snapshots
â”œâ”€â”€ packages/
â”‚   â””â”€â”€ kantair-ui/             # Shared Minimal Spatial Glass tokens, VU meter, Orb, types
â”œâ”€â”€ apps/
â”‚   â”œâ”€â”€ kantair-host/           # Tauri v2 Windows (+ future Android TV) Host app
â”‚   â””â”€â”€ kantair-mic/            # Tauri v2 Android (+ future iOS) Mic app
â””â”€â”€ docs/
    â””â”€â”€ kantair-spec.md         # Design spec & architecture notes
```

### Real-Time Audio Thread Rules
1. **Zero allocations & zero locks** inside `IAudioClient3` / `Oboe` callbacks â€” no `Vec` growth, no `Mutex::lock()`, no logging, no network syscalls.
2. **Lock-free handoff** via `ringbuf` (SPSC queues between network thread â†” audio thread) and atomic parameter structs (`AtomicU32` / `f32::to_bits`) for UI gain, mute, gate, and reverb changes.
3. **Throttled telemetry** â€” audio thread updates atomic peak/RMS/xrun counters; a 30â€“60 Hz UI timer publishes snapshots to React via Tauri events.
4. **Trait-based audio backend** â€” `AudioInput` / `AudioOutput` traits let Windows use direct `IAudioClient3` (`windows-rs`), Android/Android TV use `oboe`, and future macOS/iOS plug in `CoreAudio` / `cpal` without touching the mixer or DSP.

---

## 4. Network Discovery, Pairing & UDP Wire Protocol

### Discovery & Pairing Flow
1. **mDNS Auto-Discovery:** Host advertises `_kantair._udp.local.` with TXT records (`name`, `ver`, `pin_required`, `port`). Phones list discovered rooms automatically.
2. **QR Code & Manual IP Fallback:** Host displays a QR encoding:
   `kantair://join?ip=<lan-ip>&port=<ctrl-port>&pin=<optional>`
   Works seamlessly on mesh/guest routers that drop multicast packets.
3. **Optional 4-Digit Room PIN:** Off by default for zero-friction home Wi-Fi; toggleable on the Host to block unauthorized mic joins on shared/dorm networks.
4. **Control Channel:** Lightweight handshake assigns a unique `client_id` (1 byte), confirms active codec (`PCM` or `Opus`), and exchanges periodic heartbeats/RTT timestamps for the live `ms` indicator.

### Binary UDP Audio Packet Layout (12-Byte Header)

```text
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|         Magic ("KT")          |   Version (1) |  Codec/Flags  |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|   client_id   |           seq_num (24-bit)                    |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                         timestamp_us                          |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                    Audio Payload (PCM / Opus)                 |
|                  (variable length, <= 1200 B)                 |
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

- **`Codec/Flags` byte:** bit 0â€“1 codec (`0x00` = PCM16 mono 48 kHz, `0x01` = Opus mono 48 kHz), bit 2 = `muted/PTT-released`, bit 3 = `comfort-silence / DTX`, bits 4â€“7 reserved.
- **Keep packets under MTU (1200 B)** so Wi-Fi never fragments UDP datagrams.

### Dual-Mode Codec Specification

| Mode | Frame Size | Sample Format | Payload Size / Packet | Bandwidth / Mic | Best For |
| :--- | :---: | :--- | :---: | :---: | :--- |
| **PCM (Default)** | 5 ms (240 samples) | 48 kHz, mono, 16-bit LE | 480 B (+ 12 B hdr) | ~787 kbps | Clean 5 GHz Wi-Fi, absolute lowest latency & zero CPU encode |
| **Opus (Switchable)** | 5 ms or 10 ms | 48 kHz, mono, 64â€“96 kbps | ~40â€“120 B (+ 12 B hdr) | ~70â€“115 kbps | 2.4 GHz / congested party Wi-Fi, 4+ mics, built-in Packet Loss Concealment (PLC) |

### Adaptive Jitter Buffer & Clock Drift
- Each connected `client_id` owns an independent ring-buffer jitter queue targeting **1â€“2 frames (5â€“10 ms)** on clean LANs and auto-expanding toward **20 ms** if packet arrival variance spikes.
- If a packet arrives late/dropped: PCM fades/repeats briefly to prevent clicks; Opus triggers native PLC.
- Tiny crystal clock mismatches (~10â€“50 ppm between phone and PC) are absorbed by gradually dropping or duplicating a single zero-crossing/low-energy sample when the queue drifts past high/low watermarksâ€”keeping multi-mic karaoke locked for hours.

---

## 5. Vocal DSP Pipeline ("Karaoke Essentials")

Every stage runs in `f32` mono (stereo after reverb send) on the host audio thread with **zero dry-path lookahead**, preserving the latency budget while sounding genuinely karaoke-ready.

### Per-Channel Chain
1. **Input Gain Trim** â€” phone-controlled trim (`-12 dB` to `+18 dB`) + optional host trim.
2. **100 Hz High-Pass Filter** â€” 2nd-order Butterworth biquad cutting handling thumps, plosives, and subwoofer rumble bleed.
3. **Gentle Noise Gate** â€” fast attack (~2 ms), smooth release (~120 ms) with soft hysteresis; automatically quiets idle mics sitting near speakers to prevent room-bleed buildup during duets.
4. **Channel Volume / Mute / PTT** â€” smoothed gain ramp (prevents pops on mute/unmute).
5. **Peak & RMS VU Metering** â€” updates atomic values for live UI bars and ring animations.

### Master Bus
1. **Dry Mix Sum** â€” combines all active mic channels.
2. **Parallel Wet Karaoke FX** â€” Schroeder/Freeverb-style algorithmic reverb + subtle slapback echo delay mixed in parallel (zero added latency on dry voice).
3. **Master Gain** â€” overall vocal level relative to backing track.
4. **Soft-Knee Brickwall Limiter** â€” catches sudden shouts/cheers and multi-mic chorus peaks so output never harshly clips.

---

## 6. Platform-Specific Engineering Notes

### Windows Host (`Kantair`)
- **WASAPI Shared Low-Latency (`IAudioClient3::InitializeSharedAudioStream`):** Avoids Exclusive Mode so YouTube, Spotify, or karaoke apps play normally through the OS mixer alongside live vocals.
- **Selectable Output Device:** Enumerates active render endpoints so users can target physical speakers/HDMI directly or route processed vocals into **VB-Cable** / virtual mics for OBS, Discord, or UltraStar.
- **Firewall Onboarding:** Prompt cleanly for a private-network Windows Firewall allow rule for Kantair's UDP port during first launch.

### Android Mic (`Kantair Mic`)
- **Native Audio:** `oboe` crate targeting `AAudio` with `PerformanceMode::LowLatency`, `InputPreset::Unprocessed` (or `VoicePerformance` fallback) to bypass built-in speech noise cancellation that garbles sustained singing notes.
- **Background Survival:** Android Foreground Service (`FOREGROUND_SERVICE_MICROPHONE`) keeps audio streaming if the screen locks or the singer switches apps to check lyrics, paired with optional **Keep Screen Awake** (`WAKE_LOCK`).
- **Required Manifest Permissions:**
  - `android.permission.RECORD_AUDIO`
  - `android.permission.INTERNET`
  - `android.permission.ACCESS_WIFI_STATE`
  - `android.permission.CHANGE_WIFI_MULTICAST_STATE` *(for mDNS)*
  - `android.permission.FOREGROUND_SERVICE`
  - `android.permission.FOREGROUND_SERVICE_MICROPHONE`
  - `android.permission.WAKE_LOCK`
  - `android.permission.CAMERA` *(optional, QR scanning)*

### Future Expansion Roadmap
- **Android TV Host:** Explicit D-pad spatial focus rings and keyboard-navigable React UI; leverage **All-in-One Mode** to avoid OEM TV background audio-focus restrictions.
- **iOS Mic:** `AVAudioSession` configured with `.playAndRecord` + `.measurement` mode (disables speech AGC/AEC) + `CoreAudio` backend. Can be compiled and shipped via GitHub Actions macOS runners + TestFlight since no local Mac is required.

---

## 7. Machine Readiness, Licensing & Phased Roadmap

### Local Environment Audit (`C:\Users\emman`)

| Tool / SDK | Status | Notes |
| :--- | :--- | :--- |
| Node.js / npm | Installed | `C:\Program Files\nodejs\node.exe`, `npm.ps1` |
| Java | Installed | `java.exe` available |
| Android SDK & ADB | Installed | `ANDROID_HOME=C:\Users\emman\scoop\apps\android-clt\current` |
| **Rust (`rustup` / `cargo`)** | **Missing** | Required for `kantair-core` and Tauri v2 backend |
| **Android NDK** | **Missing** | `ANDROID_NDK_HOME` / `NDK_HOME` unset; needed to cross-compile Rust to Android |
| **Tauri CLI v2** | **Missing** | Install via `@tauri-apps/cli` (devDep) or `cargo install tauri-cli` |
| **MSVC C++ Build Tools / WebView2** | **Verify** | Needed for Windows Tauri compilation |

**Phase 0 Toolchain Setup Commands (Windows PowerShell):**
```powershell
# 1. Install Rust via winget
winget install Rustlang.Rustup

# 2. Add Android Rust targets (after restarting shell)
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

# 3. Install Android NDK via Android SDK Manager (matching your scoop SDK)
sdkmanager "ndk;27.2.12479018"

# 4. Persist NDK env var (restart shell after)
setx ANDROID_NDK_HOME "$env:ANDROID_HOME\ndk\27.2.12479018"

# 5. (Optional) Verify WebView2 & VS C++ Build Tools for Windows Tauri builds
winget install Microsoft.VisualStudio.2022.BuildTools
```

### Licensing
- **Recommended:** **MIT License** â€” clean, portfolio-standard, maximizes open-source contributor adoption, and imposes zero friction for future Google Play / iOS App Store distribution. *(Check Opus dependency linkage notes when enabling `opus` â€” standard `libopus` BSD-3-Clause is fully compatible with MIT.)*

### 4-Phase Build Roadmap

| Phase | Milestone | Success Criteria |
| :--- | :--- | :--- |
| **Phase 0** | Toolchain & Monorepo Bootstrap | Rust, NDK, and Tauri v2 verified; `kantair` Git repo initialized with workspace crates, `LICENSE`, `README`, and icon assets |
| **Phase 1** | **Bare Rust UDP Latency Spike** | Android phone captures via `oboe` â†’ 5 ms PCM over UDP â†’ Windows plays via `WASAPI` `IAudioClient3`; real-world LAN ms measured & validated before UI work |
| **Phase 2** | **Kantair Host & Mic v1 MVP** | Both Tauri v2 Minimal Spatial Glass apps working end-to-end: mDNS + QR + optional PIN, multi-mic mixing, Karaoke Essentials DSP, VB-Cable device selector, Android Foreground Service |
| **Phase 3** | **Polish & Multi-Platform Expansion** | Switchable Opus + PLC tuning, optional All-in-One karaoke player mode, Android TV D-pad UI pass, GitHub Actions CI for Windows/Android (+ macOS runner for iOS TestFlight) |
