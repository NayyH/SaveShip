import { useEffect, useRef } from "react";

/** From 0 to 1, or "unknown" when there is nothing to count yet. */
export type Progress = number | "unknown";

/** A green bar along the bottom of the window. */
export function ProgressBar({ progress, label }: { progress: Progress; label: string }) {
  const bar = useRef<HTMLDivElement>(null);

  // Opening it as a popover puts it in front of a dialog that is already open.
  useEffect(() => {
    bar.current?.showPopover();
  }, []);

  const percent = progress === "unknown" ? undefined : toPercent(progress);
  return (
    <div
      ref={bar}
      popover="manual"
      className="progress"
      role="progressbar"
      aria-label={label}
      aria-valuenow={percent}
    >
      <div
        className={percent === undefined ? "waiting" : undefined}
        style={percent === undefined ? undefined : { width: `${percent}%` }}
      />
    </div>
  );
}

export function toPercent(progress: number): number {
  return Math.round(progress * 100);
}
