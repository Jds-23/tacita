import { QR_SIZE, qrMatrix } from "./qr";

const QUIET = 4;
const VIEW = QR_SIZE + QUIET * 2;

export function QrCode({ text, label }: { text: string; label: string }) {
  const path = qrMatrix(text)
    .flatMap((row, down) => row.map((isDark, across) => (isDark ? `M${across + QUIET} ${down + QUIET}h1v1h-1z` : "")))
    .join("");
  return (
    <svg className="qr" role="img" aria-label={label} viewBox={`0 0 ${VIEW} ${VIEW}`} shapeRendering="crispEdges">
      <rect width={VIEW} height={VIEW} fill="#ffffff" />
      <path d={path} fill="#000000" />
    </svg>
  );
}
