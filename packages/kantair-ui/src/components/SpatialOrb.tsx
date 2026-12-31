import React from 'react';

export interface SpatialOrbProps {
  variant?: 'host' | 'mic';
  active?: boolean;
  /** Normalized audio level in [0, 1]. */
  level?: number;
  size?: number;
  label?: string;
  sublabel?: string;
  onClick?: () => void;
  onPointerDown?: () => void;
  onPointerUp?: () => void;
  onPointerLeave?: () => void;
}

export const SpatialOrb: React.FC<SpatialOrbProps> = ({
  variant = 'mic',
  active = true,
  level = 0,
  size = 180,
  label,
  sublabel,
  onClick,
  onPointerDown,
  onPointerUp,
  onPointerLeave,
}) => {
  const clamped = Math.max(0, Math.min(1, level));
  const ringScale1 = 1 + clamped * (variant === 'mic' ? 0.22 : 0.14);
  const ringScale2 = 1 + clamped * (variant === 'mic' ? 0.36 : 0.22);
  const ringOpacity = active ? 0.28 + clamped * 0.55 : 0.12;

  return (
    <button
      type="button"
      className={`spatial-orb-button ${active ? '' : 'spatial-orb-button--muted'}`}
      style={{ width: size + 96, height: size + 96 }}
      onClick={onClick}
      onPointerDown={onPointerDown}
      onPointerUp={onPointerUp}
      onPointerLeave={onPointerLeave}
      aria-pressed={active}
      aria-label={label ?? (active ? 'Active' : 'Muted')}
    >
      <span
        className="spatial-orb-ring"
        style={{
          width: size + 36,
          height: size + 36,
          opacity: ringOpacity,
          transform: `scale(${ringScale1})`,
        }}
      />
      <span
        className="spatial-orb-ring"
        style={{
          width: size + 74,
          height: size + 74,
          opacity: ringOpacity * 0.55,
          transform: `scale(${ringScale2})`,
        }}
      />
      {variant === 'host' && (
        <span
          className="spatial-orb-ring"
          style={{
            width: size + 104,
            height: size + 104,
            opacity: ringOpacity * 0.32,
          }}
        />
      )}
      <span className="spatial-orb-core" style={{ width: size, height: size }}>
        {label && (
          <span style={{ fontSize: 15, fontWeight: 600, letterSpacing: '-0.01em' }}>
            {label}
          </span>
        )}
        {sublabel && (
          <span
            className="mono"
            style={{ fontSize: 11, opacity: 0.78, marginTop: 4 }}
          >
            {sublabel}
          </span>
        )}
      </span>
    </button>
  );
};
