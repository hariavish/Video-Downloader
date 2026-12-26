interface ProgressBarProps {
  value: number;
  variant?: "active" | "done" | "paused" | "error";
  label?: string;
}

export function ProgressBar({
  value,
  variant = "active",
  label = "Progress",
}: ProgressBarProps) {
  const clamped = Math.max(0, Math.min(100, Number.isFinite(value) ? value : 0));
  const variantClass = variant === "active" ? "" : variant;

  return (
    <div
      className="progress-track"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(clamped)}
    >
      <div
        className={`progress-fill ${variantClass}`}
        style={{ width: `${clamped}%` }}
      />
    </div>
  );
}
