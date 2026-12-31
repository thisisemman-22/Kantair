import React from 'react';
import { Icon } from './Icon';

export interface ErrorBoundaryProps {
  appName: string;
  children: React.ReactNode;
}

interface ErrorBoundaryState {
  error: Error | null;
  componentStack: string;
  copied: boolean;
}

export class ErrorBoundary extends React.Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null, componentStack: '', copied: false };

  static getDerivedStateFromError(error: Error): Partial<ErrorBoundaryState> {
    return { error };
  }

  componentDidCatch(error: Error, info: React.ErrorInfo): void {
    this.setState({ error, componentStack: info.componentStack ?? '' });
  }

  private handleCopy = () => {
    const { error, componentStack } = this.state;
    const report = [
      `Kantair Crash Report (${this.props.appName})`,
      `Time: ${new Date().toISOString()}`,
      `UA: ${navigator.userAgent}`,
      `Message: ${error?.message ?? 'Unknown error'}`,
      error?.stack ? `\nStack:\n${error.stack}` : '',
      componentStack ? `\nComponent Stack:\n${componentStack}` : '',
    ]
      .filter(Boolean)
      .join('\n');

    navigator.clipboard?.writeText(report).then(() => {
      this.setState({ copied: true });
      window.setTimeout(() => this.setState({ copied: false }), 1800);
    });
  };

  render() {
    const { error, componentStack, copied } = this.state;
    if (!error) return this.props.children;

    return (
      <div
        style={{
          minHeight: '100%',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'center',
          padding: 24,
        }}
      >
        <div
          className="glass-panel"
          role="alert"
          style={{
            width: '100%',
            maxWidth: 520,
            padding: 24,
            display: 'flex',
            flexDirection: 'column',
            gap: 14,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 10, color: 'var(--vu-clip)' }}>
            <Icon name="alert" size={22} />
            <h1 style={{ margin: 0, fontSize: 18, color: 'var(--text-primary)' }}>
              {this.props.appName} hit an unexpected error
            </h1>
          </div>
          <p style={{ margin: 0, fontSize: 13.5, color: 'var(--text-secondary)', lineHeight: 1.5 }}>
            Something went wrong while rendering the interface. Copy the crash report below to share
            with the developer, then reload.
          </p>
          <pre
            className="mono"
            style={{
              margin: 0,
              padding: 12,
              borderRadius: 12,
              background: 'var(--surface-control)',
              border: '1px solid var(--border-glass)',
              fontSize: 11.5,
              maxHeight: 220,
              overflow: 'auto',
              whiteSpace: 'pre-wrap',
              wordBreak: 'break-word',
            }}
          >
            {error.message}
            {componentStack ? `\n${componentStack.trim()}` : ''}
          </pre>
          <div style={{ display: 'flex', gap: 10, flexWrap: 'wrap' }}>
            <button
              type="button"
              className="glass-button glass-button--accent"
              onClick={this.handleCopy}
            >
              <Icon name={copied ? 'check' : 'copy'} size={15} />
              {copied ? 'Crash Report Copied' : 'Copy Crash Report'}
            </button>
            <button
              type="button"
              className="glass-button"
              onClick={() => window.location.reload()}
            >
              Reload App
            </button>
          </div>
        </div>
      </div>
    );
  }
}
