import React from 'react';
import { Icon, IconName } from './Icon';

export type FeedbackTone = 'info' | 'success' | 'warning' | 'error';

export interface AlertAction {
  label: string;
  onClick: () => void;
  primary?: boolean;
}

export interface AlertBannerProps {
  tone: FeedbackTone;
  title?: string;
  message: string;
  icon?: IconName;
  actions?: AlertAction[];
  onDismiss?: () => void;
}

export const AlertBanner: React.FC<AlertBannerProps> = ({
  tone,
  title,
  message,
  icon,
  actions,
  onDismiss,
}) => {
  const defaultIcon: IconName =
    tone === 'success' ? 'check' : tone === 'info' ? 'info' : 'alert';
  const role = tone === 'error' || tone === 'warning' ? 'alert' : 'status';

  return (
    <div
      className={`alert-banner alert-banner--${tone}`}
      role={role}
      aria-live={role === 'alert' ? 'assertive' : 'polite'}
    >
      <span className="alert-banner__icon">
        <Icon name={icon ?? defaultIcon} size={18} />
      </span>
      <div className="alert-banner__body">
        {title && <div className="alert-banner__title">{title}</div>}
        <div className="alert-banner__message">{message}</div>
        {actions && actions.length > 0 && (
          <div className="alert-banner__actions">
            {actions.map((a) => (
              <button
                key={a.label}
                type="button"
                className={`glass-button ${a.primary ? 'glass-button--accent' : ''}`}
                style={{ minHeight: 36, padding: '6px 12px', fontSize: 12.5 }}
                onClick={a.onClick}
              >
                {a.label}
              </button>
            ))}
          </div>
        )}
      </div>
      {onDismiss && (
        <button
          type="button"
          className="icon-dismiss-btn"
          aria-label="Dismiss notification"
          onClick={onDismiss}
        >
          <Icon name="x" size={16} />
        </button>
      )}
    </div>
  );
};
