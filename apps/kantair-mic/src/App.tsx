import React, { useEffect, useMemo, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { SpatialOrb, VuMeter } from '@kantair/ui';
import { QrScannerModal } from './QrScannerModal';

interface MicSnapshot {
  connected: boolean;
  status: string;
  error: string | null;
  hostIp: string | null;
  clientId: number | null;
  activeCodec: 'pcm16' | 'opus';
  muted: boolean;
  pttMode: boolean;
  gainTrimDb: number;
  level: number;
  rttMs: number;
  packetsSent: number;
  autoReconnect: boolean;
  sampleRateHz: number;
  frameSamples5ms: number;
  defaultAudioPort: number;
  mdnsServiceType: string;
}

interface DiscoveredHost {
  fullname: string;
  name: string;
  ip: string;
  controlPort: number;
  audioPort: number;
  pinRequired: boolean;
}

const FALLBACK_SNAPSHOT: MicSnapshot = {
  connected: false,
  status: 'Ready',
  error: null,
  hostIp: null,
  clientId: null,
  activeCodec: 'pcm16',
  muted: false,
  pttMode: false,
  gainTrimDb: 0,
  level: 0,
  rttMs: 0,
  packetsSent: 0,
  autoReconnect: true,
  sampleRateHz: 48000,
  frameSamples5ms: 240,
  defaultAudioPort: 47811,
  mdnsServiceType: '_kantair._udp.local.',
};

const MIC_SETTINGS_KEY = 'kantair.mic.settings.v1';

interface SavedMicSettings {
  theme?: 'dark' | 'light';
  clientName?: string;
  hostIp?: string;
  controlPort?: string;
  preferredCodec?: 'pcm' | 'opus';
  pttMode?: boolean;
  gainTrimDb?: number;
  autoReconnect?: boolean;
}

function loadMicSettings(): SavedMicSettings {
  try {
    const raw = window.localStorage.getItem(MIC_SETTINGS_KEY);
    return raw ? (JSON.parse(raw) as SavedMicSettings) : {};
  } catch {
    return {};
  }
}

export const App: React.FC = () => {
  const initial = useMemo(() => loadMicSettings(), []);
  const [theme, setTheme] = useState<'dark' | 'light'>(initial.theme ?? 'dark');
  const [snapshot, setSnapshot] = useState<MicSnapshot>(FALLBACK_SNAPSHOT);
  const [discovered, setDiscovered] = useState<DiscoveredHost[]>([]);
  const [showJoin, setShowJoin] = useState(true);
  const [showScanner, setShowScanner] = useState(false);
  const [clientName, setClientName] = useState(initial.clientName ?? 'Singer');
  const [hostIp, setHostIp] = useState(initial.hostIp ?? '127.0.0.1');
  const [controlPort, setControlPort] = useState(initial.controlPort ?? '47810');
  const [roomPin, setRoomPin] = useState('');
  const [pairingUri, setPairingUri] = useState('');
  const [preferredCodec, setPreferredCodec] = useState<'pcm' | 'opus'>(initial.preferredCodec ?? 'pcm');
  const [autoReconnect, setAutoReconnect] = useState(initial.autoReconnect ?? true);
  const [testTone, setTestTone] = useState(false);
  const [connectError, setConnectError] = useState<string | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [pttHeld, setPttHeld] = useState(false);

  const effectiveMuted = snapshot.pttMode ? !pttHeld : snapshot.muted;
  const isLive = snapshot.connected && !effectiveMuted;
  const isReconnecting = snapshot.status.toLowerCase().includes('reconnect');

  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme);
  }, [theme]);

  useEffect(() => {
    if (typeof initial.gainTrimDb === 'number') {
      invoke('set_mic_gain_trim', { gainDb: initial.gainTrimDb }).catch(() => {});
    }
    if (initial.pttMode) {
      invoke('set_mic_ptt_mode', { pttMode: true }).catch(() => {});
      invoke('set_mic_muted', { muted: true }).catch(() => {});
    }
  }, [initial]);

  useEffect(() => {
    try {
      const payload: SavedMicSettings = {
        theme,
        clientName,
        hostIp,
        controlPort,
        preferredCodec,
        pttMode: snapshot.pttMode,
        gainTrimDb: snapshot.gainTrimDb,
        autoReconnect,
      };
      window.localStorage.setItem(MIC_SETTINGS_KEY, JSON.stringify(payload));
    } catch {
      // Ignore storage failures.
    }
  }, [
    theme,
    clientName,
    hostIp,
    controlPort,
    preferredCodec,
    snapshot.pttMode,
    snapshot.gainTrimDb,
    autoReconnect,
  ]);

  useEffect(() => {
    let active = true;
    const poll = () => {
      invoke<MicSnapshot>('get_mic_snapshot')
        .then((snap) => {
          if (active) setSnapshot(snap);
        })
        .catch(() => {});
    };
    poll();
    const id = window.setInterval(poll, 50);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, []);

  useEffect(() => {
    if (!showJoin) return;
    let active = true;
    const pollHosts = () => {
      invoke<DiscoveredHost[]>('list_discovered_hosts')
        .then((list) => {
          if (active) setDiscovered(list);
        })
        .catch(() => {});
    };
    pollHosts();
    const id = window.setInterval(pollHosts, 1500);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [showJoin]);

  const handleConnect = async (ipOverride?: string, portOverride?: number) => {
    setConnectError(null);
    setConnecting(true);
    try {
      const targetIp = (ipOverride ?? hostIp).trim();
      const targetPort = portOverride ?? (Number(controlPort) || 47810);
      await invoke('connect_host', {
        hostIp: targetIp,
        controlPort: targetPort,
        clientName: clientName.trim() || 'Singer',
        pin: roomPin.trim() || null,
        codec: preferredCodec,
        testTone,
        autoReconnect,
      });
      setShowJoin(false);
    } catch (err) {
      setConnectError(String(err));
    } finally {
      setConnecting(false);
    }
  };

  const handleConnectUri = async (uriOverride?: string) => {
    const targetUri = (uriOverride ?? pairingUri).trim();
    if (!targetUri) return;
    setConnectError(null);
    setConnecting(true);
    try {
      await invoke('connect_pairing_uri', {
        uri: targetUri,
        clientName: clientName.trim() || 'Singer',
        codec: preferredCodec,
        autoReconnect,
      });
      setPairingUri(targetUri);
      setShowJoin(false);
    } catch (err) {
      setConnectError(String(err));
    } finally {
      setConnecting(false);
    }
  };

  const handleDisconnect = () => {
    invoke('disconnect_host').catch(() => {});
    setShowJoin(true);
  };

  const handleToggleOpenMute = () => {
    if (!snapshot.pttMode) {
      invoke('set_mic_muted', { muted: !snapshot.muted }).catch(() => {});
    }
  };

  const handleSetMode = (pttMode: boolean) => {
    setPttHeld(false);
    invoke('set_mic_ptt_mode', { pttMode }).catch(() => {});
    invoke('set_mic_muted', { muted: pttMode }).catch(() => {});
  };

  const handleGainChange = (gainDb: number) => {
    setSnapshot((prev) => ({ ...prev, gainTrimDb: gainDb }));
    invoke('set_mic_gain_trim', { gainDb }).catch(() => {});
  };

  const handlePtt = (held: boolean) => {
    if (!snapshot.pttMode) return;
    setPttHeld(held);
    invoke('set_mic_muted', { muted: !held }).catch(() => {});
  };

  return (
    <div className="mic-shell">
      <header className="glass-panel mic-topbar">
        <span className="glass-pill">
          <span className={`status-dot ${isLive ? 'status-dot--live' : ''}`} />
          <span>{snapshot.connected ? snapshot.hostIp : isReconnecting ? 'Reconnecting…' : snapshot.status}</span>
          <span className="mono" style={{ fontSize: 11, color: 'var(--text-muted)' }}>
            {snapshot.connected && snapshot.rttMs > 0 ? `${snapshot.rttMs.toFixed(0)} ms` : '-- ms'}
          </span>
        </span>
        <div style={{ display: 'flex', gap: 8 }}>
          {snapshot.connected ? (
            <button type="button" className="glass-button" onClick={handleDisconnect}>
              Disconnect
            </button>
          ) : (
            <button
              type="button"
              className="glass-button"
              onClick={() => setShowJoin((v) => !v)}
            >
              {showJoin ? 'Hide' : 'Connect'}
            </button>
          )}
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
        {showJoin && !snapshot.connected && !isReconnecting ? (
          <section className="glass-panel join-sheet">
            <div className="mic-row">
              <strong style={{ fontSize: 14.5 }}>Connect to Kantair Host</strong>
              <span className="mono" style={{ fontSize: 10.5 }}>
                {snapshot.mdnsServiceType}
              </span>
            </div>

            {discovered.length > 0 && (
              <div className="host-list">
                {discovered.map((h) => (
                  <button
                    key={h.fullname}
                    type="button"
                    className="host-item"
                    onClick={() => {
                      setHostIp(h.ip);
                      setControlPort(String(h.controlPort));
                      if (!h.pinRequired) {
                        void handleConnect(h.ip, h.controlPort);
                      }
                    }}
                  >
                    <span style={{ fontWeight: 600, fontSize: 13 }}>{h.name}</span>
                    <span className="mono" style={{ fontSize: 11, color: 'var(--text-secondary)' }}>
                      {h.ip} {h.pinRequired ? '· PIN' : ''}
                    </span>
                  </button>
                ))}
              </div>
            )}

            <input
              className="join-input"
              style={{ fontFamily: 'var(--font-ui)' }}
              placeholder="Your singer name"
              value={clientName}
              onChange={(e) => setClientName(e.target.value)}
            />

            <div className="join-grid">
              <input
                className="join-input"
                placeholder="Host IP (192.168.1.42)"
                value={hostIp}
                onChange={(e) => setHostIp(e.target.value)}
              />
              <input
                className="join-input"
                placeholder="Port"
                value={controlPort}
                onChange={(e) => setControlPort(e.target.value.replace(/\D/g, ''))}
              />
            </div>

            <div className="join-grid">
              <input
                className="join-input"
                placeholder="Room PIN (optional)"
                maxLength={4}
                value={roomPin}
                onChange={(e) => setRoomPin(e.target.value.replace(/\D/g, ''))}
              />
              <div className="mic-segmented" role="group" aria-label="Preferred codec">
                <button
                  type="button"
                  className={preferredCodec === 'pcm' ? 'active' : ''}
                  onClick={() => setPreferredCodec('pcm')}
                >
                  PCM
                </button>
                <button
                  type="button"
                  className={preferredCodec === 'opus' ? 'active' : ''}
                  onClick={() => setPreferredCodec('opus')}
                >
                  Opus
                </button>
              </div>
            </div>

            <label className="mic-row" style={{ cursor: 'pointer', fontSize: 12 }}>
              <span>Auto-reconnect if Wi-Fi drops</span>
              <input
                type="checkbox"
                checked={autoReconnect}
                onChange={(e) => setAutoReconnect(e.target.checked)}
              />
            </label>

            <label className="mic-row" style={{ cursor: 'pointer', fontSize: 12 }}>
              <span>Send 440 Hz test tone (loopback check)</span>
              <input
                type="checkbox"
                checked={testTone}
                onChange={(e) => setTestTone(e.target.checked)}
              />
            </label>

            <div className="join-grid" style={{ gridTemplateColumns: '1fr auto' }}>
              <button
                type="button"
                className="glass-button glass-button--accent"
                disabled={connecting}
                onClick={() => void handleConnect()}
              >
                {connecting ? 'Connecting…' : 'Connect to Host'}
              </button>
              <button
                type="button"
                className="glass-button"
                onClick={() => setShowScanner(true)}
              >
                Scan QR
              </button>
            </div>

            <div className="join-grid" style={{ gridTemplateColumns: '1fr auto' }}>
              <input
                className="join-input"
                placeholder="Paste kantair://join?... URI"
                value={pairingUri}
                onChange={(e) => setPairingUri(e.target.value)}
              />
              <button
                type="button"
                className="glass-button"
                onClick={() => void handleConnectUri()}
              >
                Join
              </button>
            </div>

            {(connectError || snapshot.error) && (
              <p className="mic-error">{connectError ?? snapshot.error}</p>
            )}
          </section>
        ) : (
          <>
            <SpatialOrb
              variant="mic"
              active={isLive}
              level={isLive ? snapshot.level : 0}
              size={172}
              label={
                !snapshot.connected
                  ? 'Offline'
                  : snapshot.pttMode
                    ? pttHeld
                      ? 'Live'
                      : 'Hold to Sing'
                    : snapshot.muted
                      ? 'Muted'
                      : 'On Air'
              }
              sublabel={
                snapshot.connected
                  ? `${snapshot.activeCodec.toUpperCase()} · ${snapshot.packetsSent} pkts`
                  : 'Tap Connect above'
              }
              onClick={handleToggleOpenMute}
              onPointerDown={() => handlePtt(true)}
              onPointerUp={() => handlePtt(false)}
              onPointerLeave={() => handlePtt(false)}
            />

            <div style={{ width: '82%' }}>
              <VuMeter
                level={snapshot.level}
                orientation="horizontal"
                width={8}
                muted={!isLive}
              />
            </div>

            <p className="mic-hint">
              {snapshot.pttMode
                ? 'Hold the orb while singing; release to silence room bleed.'
                : 'Tap the orb to mute or unmute your microphone.'}
            </p>
            {snapshot.error && <p className="mic-error">{snapshot.error}</p>}
          </>
        )}
      </main>

      <footer className="glass-panel mic-dock">
        <div className="mic-segmented" role="group" aria-label="Mic transmission mode">
          <button
            type="button"
            className={!snapshot.pttMode ? 'active' : ''}
            onClick={() => handleSetMode(false)}
          >
            Open Mic
          </button>
          <button
            type="button"
            className={snapshot.pttMode ? 'active' : ''}
            onClick={() => handleSetMode(true)}
          >
            Push-to-Talk
          </button>
        </div>

        <div>
          <div className="mic-row" style={{ marginBottom: 6 }}>
            <span>Input Gain Trim</span>
            <span className="mono">
              {snapshot.gainTrimDb > 0 ? `+${snapshot.gainTrimDb}` : snapshot.gainTrimDb} dB
            </span>
          </div>
          <input
            className="spatial-range"
            type="range"
            min={-12}
            max={18}
            value={Math.round(snapshot.gainTrimDb)}
            onChange={(e) => handleGainChange(Number(e.target.value))}
          />
        </div>

        <div className="mic-row">
          <span className="mono" style={{ fontSize: 11.5 }}>
            {(snapshot.sampleRateHz / 1000).toFixed(0)} kHz · {snapshot.frameSamples5ms} samp
          </span>
          <span className="mono" style={{ fontSize: 11.5 }}>
            {snapshot.activeCodec.toUpperCase()}
          </span>
        </div>
      </footer>

      {showScanner && (
        <QrScannerModal
          onDetected={(uri) => {
            setShowScanner(false);
            void handleConnectUri(uri);
          }}
          onClose={() => setShowScanner(false)}
        />
      )}
    </div>
  );
};
