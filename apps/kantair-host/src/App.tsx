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

interface AudioDeviceInfo {
  id: string;
  name: string;
  isDefault: boolean;
  isVirtual: boolean;
  isBluetooth: boolean;
}

interface ClientSnapshot {
  clientId: number;
  name: string;
  remoteIp: string;
  volume: number;
  muted: boolean;
  remoteMuted: boolean;
  pttMode: boolean;
  gateThresholdDb: number;
  gateOpen: boolean;
  peak: number;
  rms: number;
  rttMs: number;
  packetsReceived: number;
  packetsLost: number;
  recentLossPct: number;
  resyncCount: number;
}

interface HostEvent {
  id: number;
  kind: string;
  message: string;
}

interface HostSnapshot {
  running: boolean;
  hostIp: string;
  controlPort: number;
  audioPort: number;
  mdnsServiceType: string;
  sampleRateHz: number;
  frameSamples5ms: number;
  activeCodec: 'pcm16' | 'opus';
  jitterPreset: 'ultraLow' | 'balanced' | 'partyWifi';
  echoCancel: boolean;
  outputDeviceName: string;
  outputBufferMs: number;
  outputRingMs: number;
  audioError: string | null;
  networkError: string | null;
  mdnsWarning: string | null;
  pinEnabled: boolean;
  pin: string | null;
  pairingUri: string;
  qrSvg: string;
  masterGain: number;
  reverbWet: number;
  masterMuted: boolean;
  masterPeak: number;
  limiterGr: number;
  clients: ClientSnapshot[];
  recentEvents: HostEvent[];
}

type HostMode = 'standalone' | 'all-in-one';

const FALLBACK_SNAPSHOT: HostSnapshot = {
  running: false,
  hostIp: '127.0.0.1',
  controlPort: 47810,
  audioPort: 47811,
  mdnsServiceType: '_kantair._udp.local.',
  sampleRateHz: 48000,
  frameSamples5ms: 240,
  activeCodec: 'pcm16',
  jitterPreset: 'balanced',
  echoCancel: true,
  outputDeviceName: 'Preview (no Tauri runtime)',
  outputBufferMs: 0,
  outputRingMs: 0,
  audioError: null,
  networkError: null,
  mdnsWarning: null,
  pinEnabled: false,
  pin: null,
  pairingUri: 'kantair://join?ip=127.0.0.1&port=47810',
  qrSvg: '',
  masterGain: 1,
  reverbWet: 0,
  masterMuted: false,
  masterPeak: 0,
  limiterGr: 1,
  clients: [],
  recentEvents: [],
};

const HOST_SETTINGS_KEY = 'kantair.host.settings.v1';

interface SavedHostSettings {
  theme?: 'dark' | 'light';
  selectedDeviceId?: string;
  codec?: 'pcm' | 'opus';
  jitterPreset?: 'ultraLow' | 'balanced' | 'partyWifi';
  reverbWet?: number;
  masterGain?: number;
  echoCancel?: boolean;
}

function loadHostSettings(): SavedHostSettings {
  try {
    const raw = window.localStorage.getItem(HOST_SETTINGS_KEY);
    return raw ? (JSON.parse(raw) as SavedHostSettings) : {};
  } catch {
    return {};
  }
}

function parseYouTubeEmbedUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  try {
    const u = new URL(trimmed.startsWith('http') ? trimmed : `https://${trimmed}`);
    if (u.hostname.includes('youtu.be')) {
      const id = u.pathname.replace('/', '').trim();
      return id ? `https://www.youtube-nocookie.com/embed/${id}?autoplay=1&rel=0` : null;
    }
    if (u.hostname.includes('youtube.com')) {
      const v = u.searchParams.get('v');
      if (v) return `https://www.youtube-nocookie.com/embed/${v}?autoplay=1&rel=0`;
      const parts = u.pathname.split('/').filter(Boolean);
      if ((parts[0] === 'shorts' || parts[0] === 'embed') && parts[1]) {
        return `https://www.youtube-nocookie.com/embed/${parts[1]}?autoplay=1&rel=0`;
      }
    }
  } catch {
    return null;
  }
  return null;
}

function lossPercent(client: ClientSnapshot): number {
  return Number.isFinite(client.recentLossPct) ? client.recentLossPct : 0;
}

function rttToneClass(rttMs: number): string {
  if (rttMs <= 0) return '';
  if (rttMs < 15) return 'latency-chip--good';
  if (rttMs <= 40) return 'latency-chip--warn';
  return 'latency-chip--bad';
}

export const App: React.FC = () => {
  const initial = useMemo(() => loadHostSettings(), []);
  const [theme, setTheme] = useState<'dark' | 'light'>(initial.theme ?? 'dark');
  const [mode, setMode] = useState<HostMode>('standalone');
  const [snapshot, setSnapshot] = useState<HostSnapshot>(FALLBACK_SNAPSHOT);
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);
  const [selectedDeviceId, setSelectedDeviceId] = useState<string>(initial.selectedDeviceId ?? '');
  const [showJoin, setShowJoin] = useState(false);
  const [copiedUri, setCopiedUri] = useState(false);
  const [mediaUrlInput, setMediaUrlInput] = useState('');
  const [embedUrl, setEmbedUrl] = useState<string | null>(null);
  const [localMediaUrl, setLocalMediaUrl] = useState<string | null>(null);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const [diagLog, setDiagLog] = useState<DiagnosticEntry[]>([]);
  const [showDiagnostics, setShowDiagnostics] = useState(false);
  const [uiError, setUiError] = useState<string | null>(null);
  const [dismissedLossBanner, setDismissedLossBanner] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const appliedPrefsRef = useRef(false);
  const lastEventIdRef = useRef(0);
  const pollFailCountRef = useRef(0);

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
    (tone: FeedbackTone, message: string, idOverride?: string, details?: string) => {
      recordLog(tone, 'host', message, details);
      const id = idOverride ?? `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      setToasts((prev) => [...prev.slice(-3), { id, tone, message }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, 4500);
    },
    [recordLog],
  );

  useEffect(() => {
    const onErr = (ev: ErrorEvent) => {
      recordLog('error', 'window', ev.message || 'Uncaught runtime error', ev.error?.stack);
      setUiError(ev.message || 'Unexpected runtime error');
    };
    const onRej = (ev: PromiseRejectionEvent) => {
      const reason = ev.reason instanceof Error ? ev.reason.message : String(ev.reason);
      recordLog('error', 'promise', reason, ev.reason?.stack);
      setUiError(`Unhandled error: ${reason}`);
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
    try {
      const payload: SavedHostSettings = {
        theme,
        selectedDeviceId,
        codec: snapshot.activeCodec === 'opus' ? 'opus' : 'pcm',
        jitterPreset: snapshot.jitterPreset,
        reverbWet: snapshot.reverbWet,
        masterGain: snapshot.masterGain,
        echoCancel: snapshot.echoCancel,
      };
      window.localStorage.setItem(HOST_SETTINGS_KEY, JSON.stringify(payload));
    } catch {
      // Ignore storage quota / privacy mode failures.
    }
  }, [
    theme,
    selectedDeviceId,
    snapshot.activeCodec,
    snapshot.jitterPreset,
    snapshot.reverbWet,
    snapshot.masterGain,
    snapshot.echoCancel,
  ]);

  useEffect(() => {
    invoke<AudioDeviceInfo[]>('list_output_devices')
      .then((list) => {
        setDevices(list);
        const saved = initial.selectedDeviceId
          ? list.find((d) => d.id === initial.selectedDeviceId)
          : undefined;
        const chosen = saved ?? list.find((d) => d.isDefault);
        if (chosen) {
          setSelectedDeviceId(chosen.id);
          if (saved) {
            invoke('set_output_device', { deviceId: saved.id }).catch((err) => {
              setUiError(`Could not restore output device: ${String(err)}`);
            });
          }
        }
      })
      .catch(() => {});
  }, [initial.selectedDeviceId]);

  useEffect(() => {
    if (appliedPrefsRef.current) return;
    appliedPrefsRef.current = true;
    if (initial.codec) {
      invoke('set_codec', { codec: initial.codec }).catch(() => {});
    }
    if (initial.jitterPreset) {
      invoke('set_jitter_preset', { preset: initial.jitterPreset }).catch(() => {});
    }
    if (typeof initial.reverbWet === 'number' || typeof initial.masterGain === 'number') {
      invoke('set_master_params', {
        masterGain: initial.masterGain ?? 1,
        reverbWet: initial.reverbWet ?? 0,
        muted: false,
      }).catch(() => {});
    }
    if (typeof initial.echoCancel === 'boolean') {
      invoke('set_echo_cancel', { enabled: initial.echoCancel }).catch(() => {});
    }
  }, [initial]);

  useEffect(() => {
    let active = true;
    const poll = () => {
      invoke<HostSnapshot>('get_host_snapshot')
        .then((snap) => {
          if (!active) return;
          pollFailCountRef.current = 0;
          setSnapshot(snap);
          if (snap.recentEvents?.length) {
            for (const ev of snap.recentEvents) {
              if (ev.id > lastEventIdRef.current) {
                lastEventIdRef.current = ev.id;
                const tone: FeedbackTone =
                  ev.kind === 'error'
                    ? 'error'
                    : ev.kind === 'warning'
                      ? 'warning'
                      : ev.kind === 'success'
                        ? 'success'
                        : 'info';
                pushToast(tone, ev.message, `host-ev-${ev.id}`);
              }
            }
          }
        })
        .catch((err) => {
          pollFailCountRef.current += 1;
          if (pollFailCountRef.current === 20) {
            recordLog('warning', 'ipc', 'Host status polling failed repeatedly', String(err));
          }
        });
    };
    poll();
    const id = window.setInterval(poll, 50);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [pushToast, recordLog]);

  useEffect(() => {
    return () => {
      if (localMediaUrl) URL.revokeObjectURL(localMediaUrl);
    };
  }, [localMediaUrl]);

  const activeDevice = devices.find((d) => d.id === selectedDeviceId);
  const highLossClient = snapshot.clients.find(
    (c) => c.packetsReceived >= 100 && lossPercent(c) >= 8,
  );
  const qrDataUri = useMemo(() => {
    if (!snapshot.qrSvg) return '';
    return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(snapshot.qrSvg)))}`;
  }, [snapshot.qrSvg]);

  const handleOutputChange = (deviceId: string) => {
    setSelectedDeviceId(deviceId);
    setUiError(null);
    invoke('set_output_device', { deviceId: deviceId || null }).catch((err) => {
      const msg = `Failed to switch output device: ${String(err)}`;
      setUiError(msg);
      pushToast('error', msg);
    });
  };

  const handleCodecChange = (codec: 'pcm' | 'opus') => {
    invoke('set_codec', { codec })
      .then(() => {
        pushToast('info', `Codec set to ${codec === 'opus' ? 'Opus (PLC enabled)' : 'PCM16 (5 ms raw)'}`);
      })
      .catch((err) => {
        pushToast('error', String(err));
      });
  };

  const handleJitterPresetChange = (preset: 'ultraLow' | 'balanced' | 'partyWifi') => {
    setSnapshot((prev) => ({ ...prev, jitterPreset: preset }));
    setDismissedLossBanner(false);
    invoke('set_jitter_preset', { preset })
      .then(() => {
        const label =
          preset === 'ultraLow'
            ? 'Ultra-Low (5 ms)'
            : preset === 'partyWifi'
              ? 'Party Wi-Fi (20 ms)'
              : 'Balanced (10 ms)';
        pushToast('info', `Buffer switched to ${label}`);
      })
      .catch((err) => {
        pushToast('error', String(err));
      });
  };

  const handleTogglePin = () => {
    invoke<string | null>('set_room_pin', { enabled: !snapshot.pinEnabled, pin: null })
      .then((newPin) => {
        pushToast('info', newPin ? `Room PIN enabled (${newPin})` : 'Room PIN disabled');
      })
      .catch((err) => {
        pushToast('error', String(err));
      });
  };

  const handleMasterChange = (masterGain: number, reverbWet: number, muted: boolean) => {
    setSnapshot((prev) => ({ ...prev, masterGain, reverbWet, masterMuted: muted }));
    invoke('set_master_params', { masterGain, reverbWet, muted }).catch(() => {});
  };

  const handleToggleEchoCancel = () => {
    const next = !snapshot.echoCancel;
    setSnapshot((prev) => ({ ...prev, echoCancel: next }));
    invoke('set_echo_cancel', { enabled: next })
      .then(() => {
        pushToast('info', next ? 'Echo suppression enabled' : 'Echo suppression disabled');
      })
      .catch((err) => {
        pushToast('error', `Could not update echo suppression: ${String(err)}`);
      });
  };

  const handleChannelChange = (
    client: ClientSnapshot,
    patch: Partial<Pick<ClientSnapshot, 'volume' | 'muted' | 'gateThresholdDb'>>,
  ) => {
    const volume = patch.volume ?? client.volume;
    const muted = patch.muted ?? client.muted;
    const gateThresholdDb = patch.gateThresholdDb ?? client.gateThresholdDb;
    invoke('set_channel_params', {
      clientId: client.clientId,
      volume,
      muted,
      gateThresholdDb,
    }).catch((err) => {
      pushToast('error', `Could not update ${client.name}: ${String(err)}`);
    });
  };

  const handleKick = (clientId: number) => {
    invoke('kick_client', { clientId }).catch((err) => {
      pushToast('error', `Could not remove singer: ${String(err)}`);
    });
  };

  const handleCopyUri = () => {
    navigator.clipboard
      ?.writeText(snapshot.pairingUri)
      .then(() => {
        setCopiedUri(true);
        pushToast('success', 'Pairing URI copied to clipboard');
        window.setTimeout(() => setCopiedUri(false), 1600);
      })
      .catch(() => {
        pushToast('error', 'Clipboard unavailable — copy the URI manually');
      });
  };

  const handleLoadYouTube = () => {
    const parsed = parseYouTubeEmbedUrl(mediaUrlInput);
    if (!parsed) {
      setMediaError('Enter a valid YouTube link (watch, youtu.be, or shorts).');
      return;
    }
    setMediaError(null);
    if (localMediaUrl) {
      URL.revokeObjectURL(localMediaUrl);
      setLocalMediaUrl(null);
    }
    setEmbedUrl(parsed);
  };

  const handlePickLocalFile = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    if (localMediaUrl) URL.revokeObjectURL(localMediaUrl);
    setEmbedUrl(null);
    setMediaError(null);
    setLocalMediaUrl(URL.createObjectURL(file));
  };

  const handleRetryHostStart = () => {
    invoke('retry_host_start')
      .then(() => {
        pushToast('success', 'Host server restarted successfully');
      })
      .catch((err) => {
        const msg = `Retry failed: ${String(err)}`;
        setUiError(msg);
        pushToast('error', msg);
      });
  };

  const handleCopyText = (text: string, label: string) => {
    navigator.clipboard
      ?.writeText(text)
      .then(() => pushToast('success', `${label} copied`))
      .catch(() => pushToast('error', 'Clipboard unavailable'));
  };

  const limiterActive = snapshot.limiterGr < 0.96;
  const errorCount = diagLog.filter((d) => d.tone === 'error').length;

  return (
    <div className="host-shell">
      <header className="glass-panel topbar">
        <div className="brand-group">
          <span className="brand-dot" aria-hidden="true" />
          <div>
            <div className="brand-title">Kantair</div>
            <div className="brand-sub mono">
              {snapshot.hostIp}:{snapshot.audioPort} · {(snapshot.sampleRateHz / 1000).toFixed(0)} kHz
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
            aria-label="Output audio device"
            value={selectedDeviceId}
            onChange={(e) => handleOutputChange(e.target.value)}
          >
            {devices.length === 0 ? (
              <option value="">{snapshot.outputDeviceName}</option>
            ) : (
              devices.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                  {d.isVirtual ? ' [Virtual]' : ''}
                  {d.isBluetooth ? ' [BT]' : ''}
                </option>
              ))
            )}
          </select>

          <div className="segmented" role="group" aria-label="Audio codec">
            <button
              type="button"
              className={snapshot.activeCodec === 'pcm16' ? 'active' : ''}
              onClick={() => handleCodecChange('pcm')}
            >
              PCM
            </button>
            <button
              type="button"
              className={snapshot.activeCodec === 'opus' ? 'active' : ''}
              onClick={() => handleCodecChange('opus')}
            >
              Opus
            </button>
          </div>

          <select
            className="glass-select"
            aria-label="Jitter buffer preset"
            value={snapshot.jitterPreset}
            onChange={(e) =>
              handleJitterPresetChange(e.target.value as 'ultraLow' | 'balanced' | 'partyWifi')
            }
          >
            <option value="ultraLow">Buffer: Ultra-Low (5 ms)</option>
            <option value="balanced">Buffer: Balanced (10 ms)</option>
            <option value="partyWifi">Buffer: Party Wi-Fi (20 ms)</option>
          </select>

          <button
            type="button"
            className="glass-button glass-button--accent"
            onClick={() => setShowJoin((v) => !v)}
          >
            <Icon name="qr" size={15} />
            QR / Join
          </button>

          <button
            type="button"
            className="glass-button"
            aria-label="Open diagnostics logs"
            onClick={() => setShowDiagnostics(true)}
            style={errorCount > 0 ? { borderColor: 'rgba(239, 68, 68, 0.55)', color: 'var(--vu-clip)' } : undefined}
          >
            <Icon name={errorCount > 0 ? 'alert' : 'info'} size={15} />
            Logs{errorCount > 0 ? ` (${errorCount})` : ''}
          </button>

          <button
            type="button"
            className="glass-button"
            aria-label={`Switch to ${theme === 'dark' ? 'light' : 'dark'} theme`}
            onClick={() => setTheme((t) => (t === 'dark' ? 'light' : 'dark'))}
          >
            <Icon name={theme === 'dark' ? 'sun' : 'moon'} size={15} />
            {theme === 'dark' ? 'Light' : 'Dark'}
          </button>
        </div>
      </header>

      <div className="alert-stack">
        {snapshot.networkError && (
          <AlertBanner
            tone="error"
            title="Host Network Server Failed"
            message="Kantair could not open its LAN ports. Close any other Kantair instance or check firewall rules."
            details={snapshot.networkError}
            actions={[
              {
                label: 'Retry Server Start',
                primary: true,
                onClick: handleRetryHostStart,
              },
            ]}
            onCopy={() => handleCopyText(snapshot.networkError ?? '', 'Network error')}
          />
        )}

        {(snapshot.audioError || uiError) && (
          <AlertBanner
            tone="error"
            title="Audio / Runtime Issue"
            message={uiError ?? snapshot.audioError ?? ''}
            details={uiError && snapshot.audioError ? snapshot.audioError : undefined}
            actions={[
              {
                label: 'Retry Default Output',
                primary: true,
                onClick: () => handleOutputChange(''),
              },
            ]}
            onCopy={() =>
              handleCopyText(
                `${uiError ?? ''}\n${snapshot.audioError ?? ''}`.trim(),
                'Error details',
              )
            }
            onDismiss={uiError ? () => setUiError(null) : undefined}
          />
        )}

        {snapshot.mdnsWarning && (
          <AlertBanner
            tone="warning"
            title="Auto-Discovery Unavailable"
            message={snapshot.mdnsWarning}
          />
        )}

        {activeDevice?.isBluetooth && (
          <AlertBanner
            tone="warning"
            title="Bluetooth Output Selected"
            message="Bluetooth audio typically adds 100–250 ms delay during live singing. Switch to wired speakers or HDMI for best timing."
          />
        )}

        {highLossClient && !dismissedLossBanner && (
          <AlertBanner
            tone="warning"
            icon="wifi-off"
            title={`High packet loss on ${highLossClient.name} (${lossPercent(highLossClient).toFixed(1)}%)`}
            message="Your Wi-Fi link is dropping frames. Switch to Party Wi-Fi buffering or Opus codec (with Packet Loss Concealment) for smoother vocals."
            actions={[
              ...(snapshot.jitterPreset !== 'partyWifi'
                ? [
                    {
                      label: 'Use Party Wi-Fi (20 ms)',
                      primary: true,
                      onClick: () => handleJitterPresetChange('partyWifi'),
                    },
                  ]
                : []),
              ...(snapshot.activeCodec !== 'opus'
                ? [
                    {
                      label: 'Switch to Opus',
                      onClick: () => handleCodecChange('opus'),
                    },
                  ]
                : []),
            ]}
            onDismiss={() => setDismissedLossBanner(true)}
          />
        )}
      </div>

      <main className="stage">
        {mode === 'standalone' ? (
          snapshot.clients.length === 0 ? (
            <section className="glass-panel mixer-empty">
              <SpatialOrb
                variant="host"
                active={snapshot.running && !snapshot.masterMuted}
                level={snapshot.masterPeak}
                size={146}
                label={snapshot.running ? 'Listening' : 'Starting'}
                sublabel={`:${snapshot.audioPort} UDP`}
                onClick={() => setShowJoin(true)}
              />
              <h2>Waiting for Kantair Mic</h2>
              <p>
                Open <strong>Kantair Mic</strong> on the same 5 GHz Wi-Fi. Discovery advertises{' '}
                <span className="mono">{snapshot.mdnsServiceType}</span>, or click{' '}
                <strong>QR / Join</strong> to scan directly.
              </p>
            </section>
          ) : (
            <section className="mixer-grid">
              {snapshot.clients.map((client) => {
                const loss = lossPercent(client);
                return (
                  <article key={client.clientId} className="glass-panel channel-strip">
                    <VuMeter
                      level={client.peak}
                      height={166}
                      muted={client.muted || client.remoteMuted}
                    />
                    <div className="channel-meta">
                      <div>
                        <div className="channel-head">
                          <span className="channel-name">{client.name}</span>
                          <span className={`latency-chip mono ${rttToneClass(client.rttMs)}`}>
                            {client.rttMs > 0
                              ? `${client.rttMs.toFixed(0)} ms`
                              : `${client.packetsReceived} pkts`}
                          </span>
                        </div>
                        <div className="channel-sub mono">
                          {client.remoteIp} · Lost {client.packetsLost} ({loss.toFixed(1)}%)
                        </div>
                      </div>

                      <div className="slider-group">
                        <div className="slider-label">
                          <span>Volume</span>
                          <span className="mono">{Math.round(client.volume * 100)}%</span>
                        </div>
                        <input
                          className="spatial-range"
                          type="range"
                          min={0}
                          max={200}
                          value={Math.round(client.volume * 100)}
                          onChange={(e) =>
                            handleChannelChange(client, { volume: Number(e.target.value) / 100 })
                          }
                        />
                      </div>

                      <div className="slider-group">
                        <div className="slider-label">
                          <span className="gate-badge">
                            <span className={`gate-dot ${client.gateOpen ? 'gate-dot--open' : ''}`} />
                            Noise Gate
                          </span>
                          <span className="mono">{Math.round(client.gateThresholdDb)} dB</span>
                        </div>
                        <input
                          className="spatial-range"
                          type="range"
                          min={-70}
                          max={-10}
                          value={Math.round(client.gateThresholdDb)}
                          onChange={(e) =>
                            handleChannelChange(client, {
                              gateThresholdDb: Number(e.target.value),
                            })
                          }
                        />
                      </div>

                      <div className="channel-actions">
                        <button
                          type="button"
                          className={`glass-button ${client.muted ? 'glass-button--accent' : ''}`}
                          style={{ flex: 1 }}
                          onClick={() => handleChannelChange(client, { muted: !client.muted })}
                        >
                          <Icon name={client.muted || client.remoteMuted ? 'mic-off' : 'mic'} size={14} />
                          {client.remoteMuted ? 'Phone Muted' : client.muted ? 'Unmute' : 'Mute'}
                        </button>
                        <button
                          type="button"
                          className="glass-button"
                          aria-label={`Remove ${client.name}`}
                          onClick={() => handleKick(client.clientId)}
                        >
                          <Icon name="user-x" size={14} />
                          Kick
                        </button>
                      </div>
                    </div>
                  </article>
                );
              })}

              <button
                type="button"
                className="add-singer-card"
                onClick={() => setShowJoin(true)}
              >
                <Icon name="plus" size={24} />
                <span>Add Singer (QR / PIN)</span>
              </button>
            </section>
          )
        ) : (
          <section className="all-in-one-stage">
            <div className="glass-panel karaoke-viewport">
              <div className="media-bar">
                <input
                  className="media-input"
                  placeholder="Paste YouTube karaoke URL (watch, youtu.be, or shorts)"
                  value={mediaUrlInput}
                  onChange={(e) => setMediaUrlInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') handleLoadYouTube();
                  }}
                />
                <button
                  type="button"
                  className="glass-button glass-button--accent"
                  onClick={handleLoadYouTube}
                >
                  Load YouTube
                </button>
                <button
                  type="button"
                  className="glass-button"
                  onClick={() => fileInputRef.current?.click()}
                >
                  Local File
                </button>
                <input
                  ref={fileInputRef}
                  type="file"
                  accept="video/*,audio/*"
                  style={{ display: 'none' }}
                  onChange={handlePickLocalFile}
                />
                {(embedUrl || localMediaUrl) && (
                  <button
                    type="button"
                    className="glass-button"
                    onClick={() => {
                      setEmbedUrl(null);
                      if (localMediaUrl) URL.revokeObjectURL(localMediaUrl);
                      setLocalMediaUrl(null);
                    }}
                  >
                    Clear
                  </button>
                )}
              </div>
              {mediaError && (
                <AlertBanner
                  tone="error"
                  message={mediaError}
                  onDismiss={() => setMediaError(null)}
                />
              )}
              <div className="media-frame">
                {embedUrl ? (
                  <iframe
                    src={embedUrl}
                    title="Karaoke Player"
                    allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture"
                    allowFullScreen
                  />
                ) : localMediaUrl ? (
                  <video src={localMediaUrl} controls autoPlay />
                ) : (
                  <>
                    <SpatialOrb variant="host" active level={snapshot.masterPeak} size={96} label="Stage" />
                    <strong style={{ fontSize: 15 }}>All-in-One Karaoke Stage</strong>
                    <p
                      style={{
                        margin: 0,
                        fontSize: 12.5,
                        color: 'var(--text-secondary)',
                        maxWidth: 360,
                      }}
                    >
                      Paste a YouTube karaoke link or pick a local video/audio file to play backing
                      tracks alongside live Kantair vocals in one window.
                    </p>
                  </>
                )}
              </div>
            </div>

            <aside className="glass-panel mixer-rail">
              <div className="channel-head">
                <strong style={{ fontSize: 14 }}>Live Mic Rail</strong>
                <span className="latency-chip mono">
                  {snapshot.clients.length} mic{snapshot.clients.length === 1 ? '' : 's'}
                </span>
              </div>
              {snapshot.clients.length === 0 ? (
                <p style={{ margin: 0, fontSize: 12.5, color: 'var(--text-secondary)' }}>
                  No phones connected yet. Open <strong>QR / Join</strong> to add singers.
                </p>
              ) : (
                snapshot.clients.map((c) => (
                  <div
                    key={c.clientId}
                    className="glass-panel"
                    style={{ padding: 12, display: 'grid', gap: 8 }}
                  >
                    <div className="channel-head">
                      <span style={{ fontSize: 13, fontWeight: 600 }}>{c.name}</span>
                      <button
                        type="button"
                        className="glass-button"
                        style={{ padding: '4px 10px', fontSize: 11.5 }}
                        onClick={() => handleChannelChange(c, { muted: !c.muted })}
                      >
                        {c.muted ? 'Unmute' : 'Mute'}
                      </button>
                    </div>
                    <VuMeter
                      level={c.peak}
                      orientation="horizontal"
                      width={7}
                      muted={c.muted || c.remoteMuted}
                    />
                    <input
                      className="spatial-range"
                      type="range"
                      min={0}
                      max={200}
                      value={Math.round(c.volume * 100)}
                      onChange={(e) =>
                        handleChannelChange(c, { volume: Number(e.target.value) / 100 })
                      }
                    />
                  </div>
                ))
              )}
            </aside>
          </section>
        )}
      </main>

      <footer className="glass-panel master-dock">
        <div className="slider-group">
          <div className="slider-label">
            <span>Karaoke Reverb / Echo</span>
            <span className="mono">{Math.round(snapshot.reverbWet * 100)}%</span>
          </div>
          <input
            className="spatial-range"
            type="range"
            min={0}
            max={100}
            value={Math.round(snapshot.reverbWet * 100)}
            onChange={(e) =>
              handleMasterChange(
                snapshot.masterGain,
                Number(e.target.value) / 100,
                snapshot.masterMuted,
              )
            }
          />
        </div>

        <div className="slider-group">
          <div className="slider-label">
            <span>Master Vocal Gain</span>
            <span className="mono">{Math.round(snapshot.masterGain * 100)}%</span>
          </div>
          <input
            className="spatial-range"
            type="range"
            min={0}
            max={200}
            value={Math.round(snapshot.masterGain * 100)}
            onChange={(e) =>
              handleMasterChange(
                Number(e.target.value) / 100,
                snapshot.reverbWet,
                snapshot.masterMuted,
              )
            }
          />
        </div>

        <span
          className="glass-pill mono"
          style={
            limiterActive
              ? { borderColor: 'rgba(245, 158, 11, 0.5)', color: 'var(--vu-caution)' }
              : undefined
          }
        >
          Limiter: {limiterActive ? `${((1 - snapshot.limiterGr) * 100).toFixed(0)}% GR` : 'Ready'}
        </span>

        <button
          type="button"
          className={`glass-button ${snapshot.echoCancel ? 'glass-button--accent' : ''}`}
          onClick={handleToggleEchoCancel}
        >
          Echo Cancel: {snapshot.echoCancel ? 'On' : 'Off'}
        </button>

        <button
          type="button"
          className={`glass-button ${snapshot.masterMuted ? 'glass-button--accent' : ''}`}
          onClick={() =>
            handleMasterChange(snapshot.masterGain, snapshot.reverbWet, !snapshot.masterMuted)
          }
        >
          {snapshot.masterMuted ? 'Unmute All' : 'Mute All'}
        </button>
      </footer>

      {showJoin && (
        <>
          <div className="join-backdrop" onClick={() => setShowJoin(false)} />
          <aside className="glass-panel join-popover" role="dialog" aria-label="Pair Kantair Mic">
            <div className="channel-head">
              <strong style={{ fontSize: 15 }}>Pair a Phone</strong>
              <button type="button" className="glass-button" onClick={() => setShowJoin(false)}>
                <Icon name="x" size={14} />
                Close
              </button>
            </div>
            {qrDataUri && (
              <div className="qr-frame">
                <img src={qrDataUri} alt="Kantair pairing QR code" />
              </div>
            )}
            <div className="join-uri mono">{snapshot.pairingUri}</div>
            <button type="button" className="glass-button" onClick={handleCopyUri}>
              <Icon name={copiedUri ? 'check' : 'copy'} size={14} />
              {copiedUri ? 'Copied!' : 'Copy Pairing URI'}
            </button>
            <div className="channel-head">
              <span
                style={{
                  display: 'inline-flex',
                  alignItems: 'center',
                  gap: 6,
                  fontSize: 12.5,
                  color: 'var(--text-secondary)',
                }}
              >
                <Icon name="shield" size={14} />
                Room PIN {snapshot.pin ? <strong className="mono">({snapshot.pin})</strong> : '(Off)'}
              </span>
              <button
                type="button"
                className={`glass-button ${snapshot.pinEnabled ? 'glass-button--accent' : ''}`}
                onClick={handleTogglePin}
              >
                {snapshot.pinEnabled ? 'Disable PIN' : 'Enable PIN'}
              </button>
            </div>
            <p style={{ margin: 0, fontSize: 11.5, color: 'var(--text-muted)', lineHeight: 1.45 }}>
              Tip: Use <strong>5 GHz Wi-Fi</strong> and wired/HDMI speakers. If a phone cannot reach
              the Host, allow Kantair on <strong>Private networks</strong> in Windows Firewall.
            </p>
          </aside>
        </>
      )}

      <ToastStack items={toasts} onDismiss={dismissToast} position="host" />

      {showDiagnostics && (
        <DiagnosticsModal
          title="Kantair Host"
          summary={{
            Version: '0.2.0-beta.3',
            Running: snapshot.running,
            Address: `${snapshot.hostIp}:${snapshot.audioPort}`,
            Codec: snapshot.activeCodec,
            Buffer: snapshot.jitterPreset,
            EchoCancel: snapshot.echoCancel,
            Output: snapshot.outputDeviceName,
            OutputBuffer: `${snapshot.outputBufferMs.toFixed(1)} ms`,
            OutputRing: `${snapshot.outputRingMs.toFixed(1)} ms`,
            Clients: snapshot.clients.length,
            Resyncs: snapshot.clients.reduce((sum, c) => sum + (c.resyncCount ?? 0), 0),
          }}
          entries={diagLog}
          onClear={() => setDiagLog([])}
          onClose={() => setShowDiagnostics(false)}
        />
      )}
    </div>
  );
};
