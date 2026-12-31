import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { SpatialOrb, VuMeter } from '@kantair/ui';

interface HostInfo {
  version: string;
  sampleRateHz: number;
  frameSamples5ms: number;
  defaultControlPort: number;
  defaultAudioPort: number;
  mdnsServiceType: string;
  pairingUri: string;
  pinEnabled: boolean;
}

type HostMode = 'standalone' | 'all-in-one';
type CodecMode = 'pcm' | 'opus';

const FALLBACK_INFO: HostInfo = {
  version: '0.1.0',
  sampleRateHz: 48000,
  frameSamples5ms: 240,
  defaultControlPort: 47810,
  defaultAudioPort: 47811,
  mdnsServiceType: '_kantair._udp.local.',
  pairingUri: 'kantair://join?ip=127.0.0.1&port=47810',
  pinEnabled: false,
};

export const App: React.FC = () => {
  const [theme, setTheme] = useState<'dark' | 'light'>('dark');
  const [mode, setMode] = useState<HostMode>('standalone');
  const [codec, setCodec] = useState<CodecMode>('pcm');
  const [outputDevice, setOutputDevice] = useState('default-speakers');
  const [showJoin, setShowJoin] = useState(false);
  const [reverbWet, setReverbWet] = useState(22);
  const [masterVol, setMasterVol] = useState(85);
  const [masterMuted, setMasterMuted] = useState(false);
  const [hostInfo, setHostInfo] = useState<HostInfo>(FALLBACK_INFO);
  const [previewLevel, setPreviewLevel] = useState(0.28);

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme);
  }, [theme]);

  useEffect(() => {
    invoke<HostInfo>('get_host_info')
      .then(setHostInfo)
      .catch(() => {
        // Running inside browser Vite dev preview without Tauri runtime.
      });
  }, []);

  useEffect(() => {
    const id = window.setInterval(() => {
      invoke<number>('preview_dsp_meter')
        .then(setPreviewLevel)
        .catch(() => {
          setPreviewLevel(0.18 + Math.abs(Math.sin(Date.now() / 650)) * 0.24);
        });
    }, 180);
    return () => window.clearInterval(id);
  }, []);

  return (
    <div className="host-shell">
      <header className="glass-panel topbar">
        <div className="brand-group">
          <span className="brand-dot" aria-hidden="true" />
          <div>
            <div className="brand-title">Kantair</div>
            <div className="brand-sub mono">
              {(hostInfo.sampleRateHz / 1000).toFixed(0)} kHz · {hostInfo.frameSamples5ms} samp
            </div>
          </div>
        </div>

        <div className="toolbar-controls">
          <div className="segmented" role="group" aria-label="Host mode">
            <button
              type="button"
              className={mode === 'standalone' ? 'active' : ''}
              onClick={() => setMode('standalone')}
            >
              Standalone Mixer
            </button>
            <button
              type="button"
              className={mode === 'all-in-one' ? 'active' : ''}
              onClick={() => setMode('all-in-one')}
            >
              All-in-One
            </button>
          </div>

          <select
            className="glass-select"
            aria-label="Output device"
            value={outputDevice}
            onChange={(e) => setOutputDevice(e.target.value)}
          >
            <option value="default-speakers">Speakers / HDMI (WASAPI Low-Latency)</option>
            <option value="vb-cable">VB-Cable (Virtual Mic Routing)</option>
          </select>

          <div className="segmented" role="group" aria-label="Codec">
            <button
              type="button"
              className={codec === 'pcm' ? 'active' : ''}
              onClick={() => setCodec('pcm')}
            >
              PCM
            </button>
            <button
              type="button"
              className={codec === 'opus' ? 'active' : ''}
              onClick={() => setCodec('opus')}
            >
              Opus
            </button>
          </div>

          <button
            type="button"
            className="glass-button glass-button--accent"
            onClick={() => setShowJoin((v) => !v)}
          >
            QR / Join
          </button>

          <button
            type="button"
            className="glass-button"
            onClick={() => setTheme((t) => (t === 'dark' ? 'light' : 'dark'))}
          >
            {theme === 'dark' ? 'Light' : 'Dark'}
          </button>
        </div>
      </header>

      <main className="stage">
        {mode === 'standalone' ? (
          <section className="glass-panel mixer-empty">
            <SpatialOrb
              variant="host"
              active={!masterMuted}
              level={masterMuted ? 0 : previewLevel}
              size={146}
              label="Listening"
              sublabel={`:${hostInfo.defaultAudioPort} UDP`}
            />
            <h2>Waiting for Kantair Mic</h2>
            <p>
              Open <strong>Kantair Mic</strong> on your phone over the same 5 GHz Wi-Fi. Auto-discovery
              advertises <span className="mono">{hostInfo.mdnsServiceType}</span>, or tap{' '}
              <strong>QR / Join</strong> to connect directly.
            </p>
          </section>
        ) : (
          <section className="all-in-one-stage">
            <div className="glass-panel karaoke-viewport">
              <SpatialOrb variant="host" active level={0.22} size={112} label="Stage" sublabel="All-in-One" />
              <h2 style={{ margin: 0, fontSize: 18 }}>All-in-One Karaoke Stage</h2>
              <p>
                Embedded YouTube / local karaoke playback plugs in here during Phase 3—sharing the same
                lock-free Kantair mixer bus (also avoids Android TV background audio limits).
              </p>
            </div>
            <aside className="glass-panel channel-strip">
              <VuMeter level={previewLevel} height={140} muted={masterMuted} />
              <div className="channel-meta">
                <div>
                  <div className="channel-head">
                    <span className="channel-name">Mic Bus</span>
                    <span className="latency-chip mono">DSP ready</span>
                  </div>
                  <p style={{ margin: '6px 0 0', fontSize: 12, color: 'var(--text-secondary)' }}>
                    100 Hz HPF · Gate · Limiter
                  </p>
                </div>
                <span className="glass-pill mono" style={{ alignSelf: 'flex-start' }}>
                  {codec.toUpperCase()} · 5 ms
                </span>
              </div>
            </aside>
          </section>
        )}
      </main>

      <footer className="glass-panel master-dock">
        <div className="slider-group">
          <div className="slider-label">
            <span>Karaoke Reverb / Echo</span>
            <span className="mono">{reverbWet}%</span>
          </div>
          <input
            className="spatial-range"
            type="range"
            min={0}
            max={100}
            value={reverbWet}
            onChange={(e) => setReverbWet(Number(e.target.value))}
          />
        </div>

        <div className="slider-group">
          <div className="slider-label">
            <span>Master Vocal Gain</span>
            <span className="mono">{masterVol}%</span>
          </div>
          <input
            className="spatial-range"
            type="range"
            min={0}
            max={100}
            value={masterVol}
            onChange={(e) => setMasterVol(Number(e.target.value))}
          />
        </div>

        <span className="glass-pill mono" title="Soft-knee limiter active on master bus">
          Limiter: Ready
        </span>

        <button
          type="button"
          className={`glass-button ${masterMuted ? 'glass-button--accent' : ''}`}
          onClick={() => setMasterMuted((m) => !m)}
        >
          {masterMuted ? 'Unmute All' : 'Mute All'}
        </button>
      </footer>

      {showJoin && (
        <aside className="glass-panel join-popover" role="dialog" aria-label="Pair Kantair Mic">
          <div className="channel-head">
            <strong style={{ fontSize: 15 }}>Pair a Phone</strong>
            <button type="button" className="glass-button" onClick={() => setShowJoin(false)}>
              Close
            </button>
          </div>
          <p style={{ margin: 0, fontSize: 12.5, color: 'var(--text-secondary)', lineHeight: 1.5 }}>
            Scan this pairing URI (QR rendering lands with live networking in Phase 2) or enter the
            Host IP manually in <strong>Kantair Mic</strong>.
          </p>
          <div className="join-uri mono">{hostInfo.pairingUri}</div>
          <div className="channel-head">
            <span style={{ fontSize: 12, color: 'var(--text-muted)' }}>Room PIN</span>
            <span className="mono" style={{ fontSize: 12 }}>
              {hostInfo.pinEnabled ? 'Required' : 'Off (Home Wi-Fi)'}
            </span>
          </div>
        </aside>
      )}
    </div>
  );
};
