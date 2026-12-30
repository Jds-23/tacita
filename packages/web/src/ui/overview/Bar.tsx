const SEGMENTS = 16;

export function Bar({ share }: { share: number }) {
  const filled = share > 0 ? Math.max(1, Math.round(share * SEGMENTS)) : 0;
  return (
    <span className="segments" aria-hidden="true">
      {Array.from({ length: SEGMENTS }, (_, index) => (
        <span key={index} data-filled={index < filled} />
      ))}
    </span>
  );
}
