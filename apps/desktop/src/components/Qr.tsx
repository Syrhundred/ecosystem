import { useMemo } from 'react';
import { encode } from 'uqr';

/** QR как один SVG-path: чёткий при любом масштабе, без внешних библиотек рендера. */
export function QrCode({ text, label, size: px = 220 }: { text: string; label: string; size?: number }) {
  const { size, path } = useMemo(() => {
    const qr = encode(text, { ecc: 'M', border: 2 });
    let d = '';
    qr.data.forEach((row, y) => row.forEach((on, x) => on && (d += `M${x} ${y}h1v1h-1z`)));
    return { size: qr.size, path: d };
  }, [text]);
  return (
    <svg
      className="qr"
      style={{ width: px, height: px }}
      viewBox={`0 0 ${size} ${size}`}
      shapeRendering="crispEdges"
      role="img"
      aria-label={label}
    >
      <rect width={size} height={size} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
}
