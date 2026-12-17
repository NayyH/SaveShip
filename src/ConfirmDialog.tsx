import type { ReactNode } from "react";
import { Dialog } from "./Dialog";

interface Props {
  title: string;
  children: ReactNode;
  onContinue: () => void;
  onCancel: () => void;
}

/** Warns about something and lets the user continue or cancel. */
export function ConfirmDialog({ title, children, onContinue, onCancel }: Props) {
  return (
    <Dialog className="warning" label={title} onClose={onCancel}>
      <h2>{title}</h2>
      {children}
      <div className="dialog-end">
        {/* First, so that pressing Enter right away is harmless. */}
        <button onClick={onCancel}>Cancel</button>
        <button className="primary" onClick={onContinue}>
          Continue
        </button>
      </div>
    </Dialog>
  );
}
