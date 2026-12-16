import { useEffect, useRef, type ReactNode } from "react";

interface Props {
  className?: string;
  label: string;
  onClose: () => void;
  children: ReactNode;
}

/** A modal window. The browser handles Escape, focus and the dimmed background. */
export function Dialog({ className, label, onClose, children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  return (
    <dialog ref={dialog} className={className} aria-label={label} onClose={onClose}>
      {children}
    </dialog>
  );
}
