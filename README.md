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
  <a href="docs/kantair-spec.md">Architecture &amp; Design Spec</a> ·
  <a href="LICENSE">MIT License</a>
</p>

---

## What Kantair Does

Apple Music Sing locks wireless phone-as-a-mic karaoke inside Apple TV + iPhone hardware. **Kantair** brings that experience to everyone:

- **Kantair (Host Mixer)** — Desktop multi-mic vocal mixer outputting via low-latency shared audio (`WASAPI` `IAudioClient3` on Windows) so YouTube, Spotify, or any karaoke app plays alongside live vocals, plus selectable virtual cable routing (e.g., VB-Cable) and an optional **All-in-One Karaoke Mode**.
- **Kantair Mic (Phone Mic)** — Dedicated mobile wireless microphone with foreground background-safe capture, interactive **Spatial Pulse Orb** Mute / Push-to-Talk, live VU halo, latency readout, and input gain trim.
- **Karaoke Essentials DSP** — Lock-free per-channel 100 Hz high-pass filter, gentle noise gate (cuts TV bleed), smooth channel gain/mute, parallel zero-dry-latency karaoke reverb/echo, and a soft-knee brickwall master limiter.
- **Dual-Mode UDP Transport** — Uncompressed 48 kHz mono 16-bit PCM (5 ms frames, default) for lowest LAN latency, plus switchable Opus (5–10 ms + PLC) for crowded Wi-Fi.

## Target Latency Budget (5 GHz LAN, Wired/HDMI Speakers)

| Stage | PCM Default | Opus Mode |
| :--- | :---: | :---: |
| Android Capture (`Oboe` / `AAudio`) | 5–10 ms | 5–10 ms |
| Frame Pack / Codec Lookahead | 5 ms | 10–15 ms |
| 5 GHz LAN Wi-Fi (UDP) | 2–5 ms | 2–5 ms |
| Adaptive Jitter Buffer | 5–10 ms | 5–10 ms |
| Lock-Free Rust DSP & Mixer | &lt; 1 ms | &lt; 1 ms |
| Windows Playback (`WASAPI` `IAudioClient3`) | 5–10 ms | 5–10 ms |
| **Estimated Total** | **~22–41 ms** | **~27–51 ms** |

> Avoid Bluetooth speakers for live singing — Bluetooth A2DP adds 100–250 ms of extra delay.

## Monorepo Layout

```text
kantair/
├── Cargo.toml                  # Shared Rust workspace
├── package.json                # npm workspaces (packages/*, apps/*)
├── assets/icons/               # Spatial Pulse Orb app icons (Host & Mic)
├── crates/
│   ├── kantair-protocol/       # Binary 12-byte UDP packet codec & pairing URIs
│   └── kantair-core/           # Audio config, PCM codec, Karaoke Essentials DSP, jitter buffer
├── packages/
│   └── kantair-ui/             # Shared Minimal Spatial Glass tokens, SpatialOrb & VuMeter
├── apps/
│   ├── kantair-host/           # Tauri v2 Windows (+ future Android TV) Host app
│   └── kantair-mic/            # Tauri v2 Android (+ future iOS) Mic app
└── docs/
    └── kantair-spec.md         # Full viability, branding & architecture spec
```

## Development Commands

```powershell
# Install JS workspace dependencies
npm install

# Build both React frontends
npm run build:web

# Run Rust workspace tests (protocol, codec, DSP, jitter buffer)
npm run test:rust

# Run web dev servers
npm run dev:host   # http://localhost:1420
npm run dev:mic    # http://localhost:1421

# Launch Tauri desktop preview windows
npm run tauri:host
npm run tauri:mic
```

## Roadmap

- [x] **Phase 0** — Brand identity, Spatial Pulse Orb icons, design spec, Rust + Tauri v2 monorepo scaffold
- [ ] **Phase 1** — Bare-metal Rust UDP audio spike (`oboe` → `WASAPI` `IAudioClient3`) & real-world latency benchmark
- [ ] **Phase 2** — Live v1 MVP: mDNS + QR + optional PIN, multi-mic mixing, VB-Cable selector, Android Foreground Service
- [ ] **Phase 3** — Opus + PLC tuning, All-in-One karaoke player mode, Android TV D-pad UI, CI for iOS TestFlight

## License

Licensed under the [MIT License](LICENSE).
