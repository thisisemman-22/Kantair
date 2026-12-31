import React, { useEffect, useRef, useState } from 'react';
import jsQR from 'jsqr';

interface QrScannerModalProps {
  onDetected: (uri: string) => void;
  onClose: () => void;
  nativeFallbackReason?: string | null;
}

export const QrScannerModal: React.FC<QrScannerModalProps> = ({
  onDetected,
  onClose,
  nativeFallbackReason,
}) => {
  const videoRef = useRef<HTMLVideoElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    let stream: MediaStream | null = null;
    let timerId: number | null = null;

    const stopAll = () => {
      if (timerId !== null) {
        window.clearInterval(timerId);
        timerId = null;
      }
      if (stream) {
        stream.getTracks().forEach((t) => t.stop());
        stream = null;
      }
    };

    const startCamera = async () => {
      if (!navigator.mediaDevices?.getUserMedia) {
        setError('Camera API unavailable on this device. Paste the pairing URI instead.');
        return;
      }
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: { ideal: 'environment' } },
          audio: false,
        });
        if (cancelled) {
          stopAll();
          return;
        }
        const video = videoRef.current;
        if (!video) return;
        video.srcObject = stream;
        await video.play();

        timerId = window.setInterval(() => {
          const v = videoRef.current;
          const c = canvasRef.current;
          if (!v || !c || v.readyState < 2) return;
          const width = v.videoWidth;
          const height = v.videoHeight;
          if (!width || !height) return;
          c.width = width;
          c.height = height;
          const ctx = c.getContext('2d', { willReadFrequently: true });
          if (!ctx) return;
          ctx.drawImage(v, 0, 0, width, height);
          const imageData = ctx.getImageData(0, 0, width, height);
          const result = jsQR(imageData.data, width, height, {
            inversionAttempts: 'dontInvert',
          });
          if (result?.data && result.data.trim().startsWith('kantair://join')) {
            const found = result.data.trim();
            stopAll();
            onDetected(found);
          }
        }, 125);
      } catch (err) {
        setError(
          err instanceof Error
            ? `Camera unavailable (${err.message}). Allow camera permission or enter IP manually.`
            : 'Camera permission denied. Enter the Host IP manually.',
        );
      }
    };

    void startCamera();
    return () => {
      cancelled = true;
      stopAll();
    };
  }, [onDetected]);

  return (
    <div
      role="dialog"
      aria-label="Scan Host QR Code"
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 50,
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        padding: 18,
        background: 'rgba(6, 8, 14, 0.78)',
        backdropFilter: 'blur(12px)',
      }}
    >
      <div
        className="glass-panel"
        style={{
          width: '100%',
          maxWidth: 380,
          padding: 18,
          display: 'flex',
          flexDirection: 'column',
          gap: 12,
        }}
      >
        <div className="mic-row">
          <strong style={{ fontSize: 15 }}>Scan Kantair QR Code</strong>
          <button type="button" className="glass-button" onClick={onClose}>
            Close
          </button>
        </div>

        <div
          style={{
            position: 'relative',
            borderRadius: 14,
            overflow: 'hidden',
            background: '#05070c',
            aspectRatio: '1 / 1',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            border: '1px solid var(--border-glass)',
          }}
        >
          <video
            ref={videoRef}
            muted
            playsInline
            style={{ width: '100%', height: '100%', objectFit: 'cover' }}
          />
          <canvas ref={canvasRef} style={{ display: 'none' }} />
          {!error && (
            <div
              aria-hidden="true"
              style={{
                position: 'absolute',
                width: '68%',
                height: '68%',
                border: '2px solid var(--accent-primary)',
                borderRadius: 18,
                boxShadow: '0 0 0 9999px rgba(0, 0, 0, 0.32)',
                pointerEvents: 'none',
              }}
            />
          )}
        </div>

        {error ? (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
            <p className="mic-error">{error}</p>
            {nativeFallbackReason && (
              <p className="mono" style={{ margin: 0, fontSize: 10.5, color: 'var(--text-muted)', wordBreak: 'break-word' }}>
                Native scanner note: {nativeFallbackReason}
              </p>
            )}
          </div>
        ) : (
          <p style={{ margin: 0, fontSize: 12.5, color: 'var(--text-secondary)', textAlign: 'center' }}>
            Point your camera at the QR code shown inside <strong>Kantair Host</strong>.
          </p>
        )}
      </div>
    </div>
  );
};
