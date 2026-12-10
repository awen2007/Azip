interface Props {
  percent: number | null | undefined;
}

export function normalizePercent(percent: number | null | undefined) {
  if (typeof percent !== "number" || !Number.isFinite(percent)) return 0;
  return Math.min(100, Math.max(0, percent));
}

export default function ProgressBar({ percent }: Props) {
  const value = normalizePercent(percent);
  const displayedValue = Math.floor(value);

  return (
    <div
      className="progress-track"
      role="progressbar"
      aria-label="任务进度"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={displayedValue}
    >
      <div className="progress-fill" style={{ width: `${value}%` }} />
    </div>
  );
}
