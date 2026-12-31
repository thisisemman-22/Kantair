import React, { useState } from 'react';
import { FeedbackTone } from './AlertBanner';
import { Icon } from './Icon';

export interface DiagnosticEntry {
  id: string;
  ts: string;
  tone: FeedbackTone;
  source: string;
  message: string;
  details?: string;
}

export interface DiagnosticsModalProps {
  title: string;
  summary: Record<string, string | number | boolean | null | undefined>;
  entries: DiagnosticEntry[];
  onClear: () => void;
  onClose: () => void;
}

export const DiagnosticsModal: React.FC<DiagnosticsModalProps> = ({
  title,
  summary,
  entries,
  onClear,
  onClose,
}) => {
  const [copied, setCopied] = useState(false);

  const handleCopyReport = () => {
    const report = {
      app: title,
      capturedAt: new Date().toISOString(),
      userAgent: navigator.userAgent,
      summary,
      logs: entries,
    };
    navigator.clipboard?.writeText(JSON.stringify(report, null, 2)).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    });
  };

  return (
    <div
      role="dialog"
      aria-label={`${title} Diagnostics`}
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 70,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: 18,
        background: 'rgba(5, 7, 12, 0.72)',
        backdropFilter: 'blur(8px)',
      }}
    >
      <div
        className="glass-panel"
        style={{
          width: '100%',
          maxWidth: 640,
          maxHeight: '86vh',
          padding: 20,
          display: 'flex',
          flexDirection: 'column',
          gap: 14,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <Icon name="info" size={18} />
            <strong style={{ fontSize: 15.5 }}>{title} Diagnostics</strong>
          </div>
          <button type="button" className="glass-button" onClick={onClose}>
            <Icon name="x" size={14} />
            Close
          </button>
        </div>

        <div
          className="mono"
          style={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fill, minmax(170px, 1fr))',
            gap: 8,
            padding: 12,
            borderRadius: 12,
            background: 'var(--surface-control)',
            border: '1px solid var(--border-glass)',
            fontSize: 11.5,
          }}
        >
          {Object.entries(summary).map(([k, v]) => (
            <div key={k} style={{ minWidth: 0 }}>
              <div style={{ color: 'var(--text-muted)', fontSize: 10.5 }}>{k}</div>
              <div style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                {v === null || v === undefined || v === '' ? '—' : String(v)}
              </div>
            </div>
          ))}
        </div>

        <div
          style={{
            flex: 1,
            minHeight: 160,
            maxHeight: 300,
            overflowY: 'auto',
            display: 'flex',
            flexDirection: 'column',
            gap: 6,
            paddingRight: 4,
          }}
        >
          {entries.length === 0 ? (
            <p style={{ margin: '18px 0', textAlign: 'center', fontSize: 13, color: 'var(--text-muted)' }}>
              No events or errors recorded in this session yet.
            </p>
          ) : (
            entries
              .slice()
              .reverse()
              .map((entry) => (
                <div
                  key={entry.id}
                  style={{
                    padding: '8px 10px',
                    borderRadius: 10,
                    background: 'var(--surface-control)',
                    borderLeft: `3px solid ${
                      entry.tone === 'error'
                        ? 'var(--vu-clip)'
                        : entry.tone === 'warning'
                          ? 'var(--vu-caution)'
                          : entry.tone === 'success'
                            ? 'var(--vu-nominal)'
                            : 'var(--accent-primary)'
                    }`,
                    fontSize: 12,
                    lineHeight: 1.4,
                  }}
                >
                  <div
                    className="mono"
                    style={{ fontSize: 10.5, color: 'var(--text-muted)', marginBottom: 2 }}
                  >
                    {entry.ts} · {entry.source} · {entry.tone.toUpperCase()}
                  </div>
                  <div style={{ wordBreak: 'break-word' }}>{entry.message}</div>
                  {entry.details && (
                    <div
                      className="mono"
                      style={{
                        marginTop: 4,
                        fontSize: 11,
                        color: 'var(--text-secondary)',
                        wordBreak: 'break-word',
                      }}
                    >
                      {entry.details}
                    </div>
                  )}
                </div>
              ))
          )}
        </div>

        <div style={{ display: 'flex', justifyContent: 'space-between', gap: 10, flexWrap: 'wrap' }}>
          <button type="button" className="glass-button" onClick={onClear}>
            Clear Log
          </button>
          <button
            type="button"
            className="glass-button glass-button--accent"
            onClick={handleCopyReport}
          >
            <Icon name={copied ? 'check' : 'copy'} size={14} />
            {copied ? 'Copied Diagnostic Report' : 'Copy Full Report'}
          </button>
        </div>
      </div>
    </div>
  );
};
