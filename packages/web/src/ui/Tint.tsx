import { useId } from "react";

const MOTIFS = [
  "M0 6h12M6 0v12",
  "M0 3q3-3 6 0t6 0M0 9q3-3 6 0t6 0",
  "M0 0l6 6 6-6M0 6l6 6 6-6",
  "M6 1.5a4.5 4.5 0 1 0 .01 0M0 7.5a4.5 4.5 0 0 1 0 9M12 7.5a4.5 4.5 0 0 0 0 9",
  "M0 12 12 0M-3 3 3-3M9 15l6-6M3 3l2 2M8 8l2 2",
  "M6 0 12 6 6 12 0 6zM6 4l2 2-2 2-2-2z",
] as const;
const DEFAULT_SEED = "00";
const MOTIF_SIZE = 12;
const SCALES = [0.8, 1, 1.2, 1.4] as const;
const ANGLE_STEP = 15;
const ANGLES = 12;

function byteAt(seed: string, position: number): number {
  const value = Number.parseInt(seed.slice(position * 2, position * 2 + 2), 16);
  return Number.isNaN(value) ? 0 : value;
}

export function Tint({ seed = DEFAULT_SEED }: { seed?: string }) {
  const id = useId();
  const motif = MOTIFS[byteAt(seed, 0) % MOTIFS.length];
  const scale = SCALES[byteAt(seed, 1) % SCALES.length];
  const angle = (byteAt(seed, 2) % ANGLES) * ANGLE_STEP;
  return (
    <svg className="tint" aria-hidden="true" focusable="false">
      <defs>
        <pattern id={id} width={MOTIF_SIZE} height={MOTIF_SIZE} patternUnits="userSpaceOnUse" patternTransform={`rotate(${angle}) scale(${scale})`}>
          <path d={motif} fill="none" stroke="currentColor" strokeWidth="1.1" />
        </pattern>
      </defs>
      <rect width="100%" height="100%" fill={`url(#${id})`} />
    </svg>
  );
}
