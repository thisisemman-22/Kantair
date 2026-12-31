import React, { useEffect, useRef, useState } from 'react';
import jsQR from 'jsqr';

interface QrScannerModalProps {
  onDetected: (uri: string) => void;
  onClose: () => void;
}

interface BarcodeDetectorLike {
  detect(source: HTMLVideoElement | HTMLCanvasElement): Promise<Array<{ rawValue?: string }>>;
}

declare global {
  interface Window {
    BarcodeDetector?: new (options?: { formats?: string[] }) => BarcodeDetectorLike;
  }
}

export const QrScannerModal: React.FC<QrScannerModalProps> = ({
  onDetected,
  onClose,
}) => {
  const videoRef = useRef<HTMLVideoElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    let stream: MediaStream | null = null;
    let timerId: number | null = null;
    let busy = false;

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

    const handleRawValue = (raw: string) => {
      const value = raw.trim();
      if (!value) return;
      if (value.startsWith('kantair://join')) {
        stopAll();
        onDetected(value);
      } else {
        setHint("Not a Kantair QR code — scan the QR shown in Kantair Host.");
      }
    };

    const startCamera = async () => {
      if (!navigator.mediaDevices?.getUserMedia) {
        setError('Camera API unavailable on this device. Paste the pairing URI instead.');
        return;
      }
      try {
        try {
          stream = await navigator.mediaDevices.getUserMedia({
            video: {
              facingMode: { ideal: 'environment' },
              width: { ideal: 1280 },
              height: { ideal: 720 },
            },
            audio: false,
          });
        } catch {
          stream = await navigator.mediaDevices.getUserMedia({
            video: true,
            audio: false,
          });
        }

        if (cancelled) {
          stopAll();
          return;
        }
        const video = videoRef.current;
        if (!video) return;
        video.srcObject = stream;
        await video.play();

        let detector: BarcodeDetectorLike | null = null;
        if (typeof window.BarcodeDetector === 'function') {
          try {
            detector = new window.BarcodeDetector({ formats: ['qr_code'] });
          } catch {
            detector = null;
          }
        }

        timerId = window.setInterval(() => {
          if (cancelled || busy) return;
          const v = videoRef.current;
          const c = canvasRef.current;
          if (!v || !c || v.readyState < 2) return;
          busy = true;

          const run = async () => {
            try {
              if (detector) {
                const results = await detector.detect(v);
                const hit = results.find((r) => Boolean(r.rawValue));
                if (hit?.rawValue) {
                  handleRawValue(hit.rawValue);
                  return;
                }
              }

              const srcW = v.videoWidth;
              const srcH = v.videoHeight;
              if (!srcW || !srcH) return;
              const scale = srcW > 640 ? 640 / srcW : 1;
              const width = Math.max(1, Math.round(srcW * scale));
              const height = Math.max(1, Math.round(srcH * scale));
              c.width = width;
              c.height = height;
              const ctx = c.getContext('2d', { willReadFrequently: true });
              if (!ctx) return;
              ctx.drawImage(v, 0, 0, width, height);
              const imageData = ctx.getImageData(0, 0, width, height);
              const result = jsQR(imageData.data, width, height, {
                inversionAttempts: 'attemptBoth',
              });
              if (result?.data) {
                handleRawValue(result.data);
              }
            } catch {
              // Ignore single-frame decode errors so scanning never crashes.
            } finally {
              busy = false;
            }
          };

          void run();
        }, 140);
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
          <p className="mic-error">{error}</p>
        ) : hint ? (
          <p style={{ margin: 0, fontSize: 12.5, color: 'var(--vu-caution)', textAlign: 'center' }}>
            {hint}
          </p>
        ) : (
          <p style={{ margin: 0, fontSize: 12.5, color: 'var(--text-secondary)', textAlign: 'center' }}>
            Point your camera at the QR code shown inside <strong>Kantair Host</strong>.
          </p>
        )}
      </div>
    </div>
  );
};
