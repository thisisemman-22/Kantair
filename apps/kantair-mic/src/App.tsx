import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  AlertBanner,
  DiagnosticEntry,
  DiagnosticsModal,
  FeedbackTone,
  Icon,
  SpatialOrb,
  ToastItem,
  ToastStack,
  VuMeter,
} from '@kantair/ui';
import { QrScannerModal } from './QrScannerModal';

interface MicSnapshot {
  connected: boolean;
  status: string;
  error: string | null;
  kicked: boolean;
  disconnectReason: string | null;
  reconnectAttempt: number;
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
  kicked: false,
  disconnectReason: null,
  reconnectAttempt: 0,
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

function friendlyConnectError(raw: string): string {
  const lower = raw.toLowerCase();
  if (lower.includes('invalid room pin') || lower.includes('pin')) {
    return 'Incorrect 4-digit Room PIN. Check the PIN shown on Kantair Host.';
  }
  if (lower.includes('room is full')) {
    return 'This Kantair room is full (max 8 singers). Ask the Host to remove an idle mic.';
  }
  if (lower.includes('timed out') || lower.includes('refused') || lower.includes('could not connect')) {
    return 'Cannot reach Kantair Host. Confirm both devices share the same 5 GHz Wi-Fi and allow Kantair on Private networks in Windows Firewall.';
  }
  return raw;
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
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [diagLog, setDiagLog] = useState<DiagnosticEntry[]>([]);
  const [showDiagnostics, setShowDiagnostics] = useState(false);
  const [mdnsWarning, setMdnsWarning] = useState<string | null>(null);
  const [nativeScanReason, setNativeScanReason] = useState<string | null>(null);
  const prevConnectedRef = useRef(false);
  const prevKickedRef = useRef(false);
  const prevErrorRef = useRef<string | null>(null);

  const effectiveMuted = snapshot.pttMode ? !pttHeld : snapshot.muted;
  const isLive = snapshot.connected && !effectiveMuted;
  const isReconnecting = snapshot.status.toLowerCase().includes('reconnect');

  const recordLog = useCallback(
    (tone: FeedbackTone, source: string, message: string, details?: string) => {
      const entry: DiagnosticEntry = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
        ts: new Date().toLocaleTimeString(),
        tone,
        source,
        message,
        details,
      };
      setDiagLog((prev) => [...prev.slice(-49), entry]);
    },
    [],
  );

  const pushToast = useCallback(
    (tone: FeedbackTone, message: string, details?: string) => {
      recordLog(tone, 'mic', message, details);
      const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      setToasts((prev) => [...prev.slice(-2), { id, tone, message }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, 4200);
    },
    [recordLog],
  );

  useEffect(() => {
    invoke<string | null>('get_mdns_warning')
      .then((w) => {
        if (w) {
          setMdnsWarning(w);
          recordLog('warning', 'mdns', w);
        }
      })
      .catch(() => {});
  }, [recordLog]);

  useEffect(() => {
    const onErr = (ev: ErrorEvent) => {
      recordLog('error', 'window', ev.message || 'Uncaught runtime error', ev.error?.stack);
      setConnectError(ev.message || 'Unexpected runtime error');
    };
    const onRej = (ev: PromiseRejectionEvent) => {
      const reason = ev.reason instanceof Error ? ev.reason.message : String(ev.reason);
      recordLog('error', 'promise', reason, ev.reason?.stack);
      setConnectError(`Unhandled error: ${reason}`);
    };
    window.addEventListener('error', onErr);
    window.addEventListener('unhandledrejection', onRej);
    return () => {
      window.removeEventListener('error', onErr);
      window.removeEventListener('unhandledrejection', onRej);
    };
  }, [recordLog]);

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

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
          if (!active) return;
          setSnapshot(snap);
          if (snap.kicked && !prevKickedRef.current) {
            setShowJoin(true);
            pushToast('error', snap.disconnectReason ?? 'Removed from session by Host');
          } else if (snap.connected && !prevConnectedRef.current) {
            pushToast('success', `Connected to ${snap.hostIp ?? 'Host'}`);
          }
          if (snap.error && snap.error !== prevErrorRef.current) {
            recordLog('error', 'engine', snap.error);
          }
          prevErrorRef.current = snap.error;
          prevConnectedRef.current = snap.connected;
          prevKickedRef.current = snap.kicked;
        })
        .catch(() => {});
    };
    poll();
    const id = window.setInterval(poll, 50);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [pushToast]);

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
      const friendly = friendlyConnectError(String(err));
      setConnectError(friendly);
      pushToast('error', 'Connection failed');
    } finally {
      setConnecting(false);
    }
  };

  const handleConnectUri = async (uriOverride?: string) => {
    const targetUri = (uriOverride ?? pairingUri).trim();
    if (!targetUri) return;
    if (!targetUri.startsWith('kantair://join')) {
      const msg = 'Not a Kantair QR code — scan the QR shown in Kantair Host.';
      setConnectError(msg);
      pushToast('warning', msg);
      return;
    }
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
      pushToast('info', 'Joining Host via QR…');
    } catch (err) {
      setConnectError(friendlyConnectError(String(err)));
    } finally {
      setConnecting(false);
    }
  };

  const handleScanQr = async () => {
    setConnectError(null);
    // Prefer the native Android/iOS barcode scanner plugin when available.
    try {
      const scanner = await import('@tauri-apps/plugin-barcode-scanner');
      const perm = await scanner.checkPermissions();
      if (perm !== 'granted') {
        const requested = await scanner.requestPermissions();
        if (requested !== 'granted') {
          const msg = 'Camera permission denied. Allow Camera in Android Settings or enter the Host IP manually.';
          setConnectError(msg);
          pushToast('warning', 'Camera permission denied');
          return;
        }
      }
      const scanned = await scanner.scan({
        windowed: false,
        formats: [scanner.Format.QRCode],
      });
      if (scanned?.content) {
        await handleConnectUri(scanned.content);
      }
      return;
    } catch (nativeErr) {
      const msg = String(nativeErr);
      recordLog('warning', 'qr-native', `Native QR scanner error: ${msg}`);
      // User explicitly cancelled the native camera screen — do not open fallback modal.
      if (msg.toLowerCase().includes('cancel')) {
        return;
      }
      // On desktop preview or when plugin is unsupported, fall back to browser jsQR modal.
      setNativeScanReason(msg);
      setShowScanner(true);
    }
  };

  const handleDisconnect = () => {
    invoke('disconnect_host').catch(() => {});
    setShowJoin(true);
    pushToast('info', 'Disconnected from Host');
  };

  const handleDismissNotice = () => {
    setConnectError(null);
    invoke('clear_mic_notice').catch(() => {});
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

  const handleCopyText = (text: string, label: string) => {
    navigator.clipboard
      ?.writeText(text)
      .then(() => pushToast('success', `${label} copied`))
      .catch(() => pushToast('error', 'Clipboard unavailable'));
  };

  const statusDotClass = snapshot.kicked
    ? 'status-dot--error'
    : isLive
      ? 'status-dot--live'
      : '';
  const errorCount = diagLog.filter((d) => d.tone === 'error').length;

  return (
    <div className="mic-shell">
      <header className="glass-panel mic-topbar">
        <span className="glass-pill">
          <span className={`status-dot ${statusDotClass}`} />
          <span style={{ maxWidth: 130, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
            {snapshot.connected
              ? snapshot.hostIp
              : isReconnecting
                ? snapshot.status
                : snapshot.kicked
                  ? 'Removed'
                  : snapshot.status}
          </span>
          <span className="mono" style={{ fontSize: 11, color: 'var(--text-muted)' }}>
            {snapshot.connected && snapshot.rttMs > 0 ? `${snapshot.rttMs.toFixed(0)} ms` : '-- ms'}
          </span>
        </span>
        <div style={{ display: 'flex', gap: 6 }}>
          {snapshot.connected ? (
            <button type="button" className="glass-button mic-touch-btn" onClick={handleDisconnect}>
              Disconnect
            </button>
          ) : (
            <button
              type="button"
              className="glass-button mic-touch-btn"
              onClick={() => setShowJoin((v) => !v)}
            >
              {showJoin ? 'Hide' : 'Connect'}
            </button>
          )}
          <button
            type="button"
            className="glass-button mic-touch-btn"
            aria-label={`Switch to ${theme === 'dark' ? 'light' : 'dark'} theme`}
            onClick={() => setTheme((t) => (t === 'dark' ? 'light' : 'dark'))}
          >
            <Icon name={theme === 'dark' ? 'sun' : 'moon'} size={15} />
          </button>
        </div>
      </header>

      <div className="mic-alerts">
        {snapshot.kicked && (
          <AlertBanner
            tone="error"
            icon="user-x"
            title="Removed by Host"
            message={
              snapshot.disconnectReason ??
              'You were removed from this karaoke session by the Host.'
            }
            actions={[
              {
                label: 'Try Reconnecting',
                primary: true,
                onClick: () => {
                  handleDismissNotice();
                  void handleConnect();
                },
              },
              {
                label: 'Dismiss',
                onClick: handleDismissNotice,
              },
            ]}
          />
        )}

        {isReconnecting && !snapshot.connected && (
          <AlertBanner
            tone="warning"
            icon="wifi-off"
            title={snapshot.status}
            message="Wi-Fi connection dropped. Attempting to rejoin automatically…"
            actions={[
              {
                label: 'Cancel',
                onClick: handleDisconnect,
              },
            ]}
          />
        )}

        {!snapshot.kicked && (connectError || snapshot.error) && (
          <AlertBanner
            tone="error"
            title="Connection / Mic Error"
            message={connectError ?? snapshot.error ?? ''}
            details={
              connectError && snapshot.error && connectError !== snapshot.error
                ? snapshot.error
                : undefined
            }
            onCopy={() =>
              handleCopyText(
                `${connectError ?? ''}\n${snapshot.error ?? ''}`.trim(),
                'Error details',
              )
            }
            onDismiss={handleDismissNotice}
          />
        )}

        {mdnsWarning && !snapshot.connected && (
          <AlertBanner
            tone="warning"
            title="Auto-Discovery Unavailable"
            message={mdnsWarning}
            onDismiss={() => setMdnsWarning(null)}
          />
        )}
      </div>

      <main className="mic-center">
        {showJoin && !snapshot.connected && !isReconnecting ? (
          <section className="glass-panel join-sheet">
            <div className="mic-row">
              <strong style={{ fontSize: 15, color: 'var(--text-primary)' }}>
                Connect to Kantair Host
              </strong>
              <span className="mono" style={{ fontSize: 10.5 }}>
                5 GHz LAN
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
                      } else {
                        pushToast('info', 'Enter the 4-digit Room PIN below to join');
                      }
                    }}
                  >
                    <span style={{ fontWeight: 600, fontSize: 13.5 }}>{h.name}</span>
                    <span className="mono" style={{ fontSize: 11, color: 'var(--text-secondary)' }}>
                      {h.ip} {h.pinRequired ? '· PIN' : ''}
                    </span>
                  </button>
                ))}
              </div>
            )}

            <button
              type="button"
              className="glass-button glass-button--accent mic-touch-btn"
              disabled={connecting}
              onClick={() => void handleScanQr()}
            >
              <Icon name="qr" size={16} />
              Scan Host QR Code
            </button>

            <div className="mic-field">
              <label htmlFor="mic-name">Singer Name</label>
              <input
                id="mic-name"
                className="join-input"
                style={{ fontFamily: 'var(--font-ui)' }}
                placeholder="Your name"
                value={clientName}
                onChange={(e) => setClientName(e.target.value)}
              />
            </div>

            <div className="join-grid">
              <div className="mic-field">
                <label htmlFor="mic-ip">Host IP Address</label>
                <input
                  id="mic-ip"
                  className="join-input"
                  placeholder="192.168.1.42"
                  value={hostIp}
                  onChange={(e) => setHostIp(e.target.value)}
                />
              </div>
              <div className="mic-field">
                <label htmlFor="mic-port">Port</label>
                <input
                  id="mic-port"
                  className="join-input"
                  placeholder="47810"
                  value={controlPort}
                  onChange={(e) => setControlPort(e.target.value.replace(/\D/g, ''))}
                />
              </div>
            </div>

            <div className="join-grid" style={{ gridTemplateColumns: '1fr 1fr' }}>
              <div className="mic-field">
                <label htmlFor="mic-pin">Room PIN (optional)</label>
                <input
                  id="mic-pin"
                  className="join-input"
                  placeholder="4 digits"
                  maxLength={4}
                  inputMode="numeric"
                  value={roomPin}
                  onChange={(e) => setRoomPin(e.target.value.replace(/\D/g, ''))}
                />
              </div>
              <div className="mic-field">
                <label>Preferred Codec</label>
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
            </div>

            <button
              type="button"
              className="glass-button mic-touch-btn"
              disabled={connecting}
              onClick={() => void handleConnect()}
            >
              {connecting ? 'Connecting…' : 'Connect Manually'}
            </button>

            <details className="mic-details">
              <summary>Advanced / Paste URI &amp; Diagnostics</summary>
              <div className="mic-details__body">
                <div className="join-grid" style={{ gridTemplateColumns: '1fr auto' }}>
                  <input
                    className="join-input"
                    placeholder="kantair://join?ip=..."
                    value={pairingUri}
                    onChange={(e) => setPairingUri(e.target.value)}
                  />
                  <button
                    type="button"
                    className="glass-button mic-touch-btn"
                    onClick={() => void handleConnectUri()}
                  >
                    Join
                  </button>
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
                  <span>Send 440 Hz test tone (diagnostics)</span>
                  <input
                    type="checkbox"
                    checked={testTone}
                    onChange={(e) => setTestTone(e.target.checked)}
                  />
                </label>
              </div>
            </details>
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
            {(snapshot.sampleRateHz / 1000).toFixed(0)} kHz · {snapshot.activeCodec.toUpperCase()}
          </span>
          <button
            type="button"
            className="glass-button"
            style={{
              minHeight: 36,
              padding: '4px 10px',
              fontSize: 12,
              ...(errorCount > 0
                ? { borderColor: 'rgba(239, 68, 68, 0.55)', color: 'var(--vu-clip)' }
                : undefined),
            }}
            onClick={() => setShowDiagnostics(true)}
          >
            <Icon name={errorCount > 0 ? 'alert' : 'info'} size={14} />
            Logs{errorCount > 0 ? ` (${errorCount})` : ''}
          </button>
        </div>
      </footer>

      {showScanner && (
        <QrScannerModal
          nativeFallbackReason={nativeScanReason}
          onDetected={(uri) => {
            setShowScanner(false);
            void handleConnectUri(uri);
          }}
          onClose={() => setShowScanner(false)}
        />
      )}

      {showDiagnostics && (
        <DiagnosticsModal
          title="Kantair Mic"
          summary={{
            Version: '0.2.0-beta.2',
            Status: snapshot.status,
            Host: snapshot.hostIp ?? 'None',
            Codec: snapshot.activeCodec,
            RTT: snapshot.rttMs > 0 ? `${snapshot.rttMs.toFixed(1)} ms` : '—',
            PacketsSent: snapshot.packetsSent,
            Kicked: snapshot.kicked,
            AutoReconnect: autoReconnect,
          }}
          entries={diagLog}
          onClear={() => setDiagLog([])}
          onClose={() => setShowDiagnostics(false)}
        />
      )}

      <ToastStack items={toasts} onDismiss={dismissToast} position="mic" />
    </div>
  );
};
