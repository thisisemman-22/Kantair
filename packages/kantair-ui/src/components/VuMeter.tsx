import React from 'react';

export interface VuMeterProps {
  /** Normalized level in [0, 1]. */
  level: number;
  orientation?: 'vertical' | 'horizontal';
  height?: number;
  width?: number;
  muted?: boolean;
}

export const VuMeter: React.FC<VuMeterProps> = ({
  level,
  orientation = 'vertical',
  height = 128,
  width = 10,
  muted = false,
}) => {
  const pct = muted ? 0 : Math.max(0, Math.min(1, level)) * 100;
  const isVertical = orientation === 'vertical';

  const gradient = isVertical
    ? 'linear-gradient(to top, var(--vu-nominal) 0%, var(--vu-nominal) 68%, var(--vu-caution) 86%, var(--vu-clip) 100%)'
    : 'linear-gradient(to right, var(--vu-nominal) 0%, var(--vu-nominal) 68%, var(--vu-caution) 86%, var(--vu-clip) 100%)';

  return (
    <div
      role="meter"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(pct)}
      style={{
        position: 'relative',
        overflow: 'hidden',
        borderRadius: 999,
        background: 'var(--vu-track)',
        width: isVertical ? width : '100%',
        height: isVertical ? height : width,
      }}
    >
      <div
        style={{
          position: 'absolute',
          left: 0,
          bottom: 0,
          width: isVertical ? '100%' : `${pct}%`,
          height: isVertical ? `${pct}%` : '100%',
          background: gradient,
          borderRadius: 999,
          transition: 'height 70ms linear, width 70ms linear',
        }}
      />
    </div>
  );
};
