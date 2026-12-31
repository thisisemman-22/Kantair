import React from 'react';
import { FeedbackTone } from './AlertBanner';
import { Icon } from './Icon';

export interface ToastItem {
  id: string;
  tone: FeedbackTone;
  message: string;
}

export interface ToastStackProps {
  items: ToastItem[];
  onDismiss: (id: string) => void;
  position?: 'host' | 'mic';
}

export const ToastStack: React.FC<ToastStackProps> = ({
  items,
  onDismiss,
  position = 'host',
}) => {
  if (items.length === 0) return null;

  return (
    <div
      className={`toast-stack toast-stack--${position}`}
      aria-live="polite"
      aria-relevant="additions"
    >
      {items.map((item) => {
        const icon =
          item.tone === 'success' ? 'check' : item.tone === 'info' ? 'info' : 'alert';
        return (
          <div
            key={item.id}
            className={`toast-item toast-item--${item.tone}`}
            role={item.tone === 'error' ? 'alert' : 'status'}
          >
            <Icon name={icon} size={16} />
            <span className="toast-item__text">{item.message}</span>
            <button
              type="button"
              className="icon-dismiss-btn"
              aria-label="Dismiss message"
              onClick={() => onDismiss(item.id)}
            >
              <Icon name="x" size={15} />
            </button>
          </div>
        );
      })}
    </div>
  );
};
