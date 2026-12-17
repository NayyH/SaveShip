import { useEffect, useRef, type ReactNode } from "react";

interface Props {
  className?: string;
  label: string;
  onClose: () => void;
  /** Adds an X in the corner, and also closes when you click outside the window. */
  easyClose?: boolean;
  children: ReactNode;
}

/** A modal window. The browser handles Escape, focus and the dimmed background. */
export function Dialog({ className, label, onClose, easyClose, children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  return (
    <dialog
      ref={dialog}
      className={className}
      aria-label={label}
      onClose={onClose}
      closedby={easyClose ? "any" : undefined}
    >
      {easyClose && (
        <button
          className="icon-button close"
          aria-label="Close"
          title="Close"
          onClick={() => dialog.current?.close()}
        >
          <svg viewBox="0 0 24 24" width="18" height="18" stroke="currentColor" aria-hidden>
            <path d="M5 5l14 14M19 5L5 19" strokeWidth="2.4" strokeLinecap="round" />
          </svg>
        </button>
      )}
      {children}
    </dialog>
  );
}
