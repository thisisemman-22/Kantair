import React, { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { SpatialOrb, VuMeter } from '@kantair/ui';

interface MicInfo {
  version: string;
  sampleRateHz: number;
  frameSamples5ms: number;
  defaultAudioPort: number;
  mdnsServiceType: string;
}

type MicMode = 'open' | 'ptt';

const FALLBACK_MIC_INFO: MicInfo = {
  version: '0.1.0',
  sampleRateHz: 48000,
  frameSamples5ms: 240,
  defaultAudioPort: 47811,
  mdnsServiceType: '_kantair._udp.local.',
};

export const App: React.FC = () => {
  const [theme, setTheme] = useState<'dark' | 'light'>('dark');
  const [micMode, setMicMode] = useState<MicMode>('open');
  const [muted, setMuted] = useState(false);
  const [pttHeld, setPttHeld] = useState(false);
  const [gainTrimDb, setGainTrimDb] = useState(0);
  const [showJoin, setShowJoin] = useState(false);
  const [hostIp, setHostIp] = useState('');
  const [roomPin, setRoomPin] = useState('');
  const [micInfo, setMicInfo] = useState<MicInfo>(FALLBACK_MIC_INFO);
  const [demoLevel, setDemoLevel] = useState(0.24);

  const isLive = micMode === 'open' ? !muted : pttHeld;

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme);
  }, [theme]);

  useEffect(() => {
    invoke<MicInfo>('get_mic_info')
      .then(setMicInfo)
      .catch(() => {
        // Running in browser Vite dev preview without Tauri runtime.
      });
  }, []);

  useEffect(() => {
    const id = window.setInterval(() => {
      setDemoLevel(isLive ? 0.22 + Math.abs(Math.sin(Date.now() / 420)) * 0.45 : 0);
    }, 120);
    return () => window.clearInterval(id);
  }, [isLive]);

  const handleOrbClick = () => {
    if (micMode === 'open') {
      setMuted((m) => !m);
    }
  };

  return (
    <div className="mic-shell">
      <header className="glass-panel mic-topbar">
        <span className="glass-pill">
          <span className={`status-dot ${isLive ? 'status-dot--live' : ''}`} />
          <span>{showJoin ? 'Pairing' : 'Ready'}</span>
          <span className="mono" style={{ fontSize: 11, color: 'var(--text-muted)' }}>
            -- ms
          </span>
        </span>
        <div style={{ display: 'flex', gap: 8 }}>
          <button
            type="button"
            className="glass-button"
            onClick={() => setShowJoin((v) => !v)}
          >
            {showJoin ? 'Done' : 'Connect'}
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

      <main className="mic-center">
        {showJoin && (
          <section className="glass-panel join-sheet" style={{ width: '100%' }}>
            <div className="mic-row">
              <strong>Connect to Kantair Host</strong>
              <span className="mono" style={{ fontSize: 11 }}>
                {micInfo.mdnsServiceType}
              </span>
            </div>
            <input
              className="join-input"
              placeholder="Host IP (e.g. 192.168.1.42)"
              value={hostIp}
              onChange={(e) => setHostIp(e.target.value)}
            />
            <input
              className="join-input"
              placeholder="Optional 4-digit Room PIN"
              maxLength={4}
              value={roomPin}
              onChange={(e) => setRoomPin(e.target.value.replace(/\D/g, ''))}
            />
            <span style={{ fontSize: 11.5, color: 'var(--text-muted)' }}>
              mDNS discovery &amp; live UDP capture land in Phase 1–2.
            </span>
          </section>
        )}

        <SpatialOrb
          variant="mic"
          active={isLive}
          level={demoLevel}
          size={172}
          label={micMode === 'ptt' ? (pttHeld ? 'Live' : 'Hold to Sing') : muted ? 'Muted' : 'On Air'}
          sublabel={isLive ? '48 kHz · PCM' : 'Tap to resume'}
          onClick={handleOrbClick}
          onPointerDown={() => {
            if (micMode === 'ptt') setPttHeld(true);
          }}
          onPointerUp={() => {
            if (micMode === 'ptt') setPttHeld(false);
          }}
          onPointerLeave={() => {
            if (micMode === 'ptt') setPttHeld(false);
          }}
        />

        <div style={{ width: '80%' }}>
          <VuMeter level={demoLevel} orientation="horizontal" width={8} muted={!isLive} />
        </div>

        <p className="mic-hint">
          {micMode === 'open'
            ? 'Tap the orb to mute or unmute your microphone.'
            : 'Hold the orb while singing; release to silence room bleed.'}
        </p>
      </main>

      <footer className="glass-panel mic-dock">
        <div className="mic-segmented" role="group" aria-label="Mic transmission mode">
          <button
            type="button"
            className={micMode === 'open' ? 'active' : ''}
            onClick={() => {
              setMicMode('open');
              setPttHeld(false);
            }}
          >
            Open Mic
          </button>
          <button
            type="button"
            className={micMode === 'ptt' ? 'active' : ''}
            onClick={() => setMicMode('ptt')}
          >
            Push-to-Talk
          </button>
        </div>

        <div>
          <div className="mic-row" style={{ marginBottom: 6 }}>
            <span>Input Gain Trim</span>
            <span className="mono">
              {gainTrimDb > 0 ? `+${gainTrimDb}` : gainTrimDb} dB
            </span>
          </div>
          <input
            className="spatial-range"
            type="range"
            min={-12}
            max={18}
            value={gainTrimDb}
            onChange={(e) => setGainTrimDb(Number(e.target.value))}
          />
        </div>

        <div className="mic-row">
          <span className="mono" style={{ fontSize: 11.5 }}>
            UDP :{micInfo.defaultAudioPort} · {micInfo.frameSamples5ms} samp
          </span>
          <span className="mono" style={{ fontSize: 11.5 }}>
            v{micInfo.version}
          </span>
        </div>
      </footer>
    </div>
  );
};
