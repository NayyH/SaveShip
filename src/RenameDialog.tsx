import { useState, type FormEvent } from "react";
import { renameGame } from "./api";
import { Dialog } from "./Dialog";

interface Props {
  name: string;
  onRenamed: (name: string) => void;
  onClose: () => void;
}

/** For games SaveShip named itself, such as "Unknown game (123)", before their first backup. */
export function RenameDialog({ name, onRenamed, onClose }: Props) {
  const [newName, setNewName] = useState(name);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await renameGame(name, newName);
      onRenamed(newName.trim());
    } catch (reason) {
      setError(String(reason));
      setSaving(false);
    }
  }

  return (
    <Dialog className="rename" label={`Rename ${name}`} onClose={onClose}>
      <h2>Rename {name}</h2>
      <p className="muted">After its first backup, the name can't change anymore.</p>
      <form onSubmit={(event) => void submit(event)}>
        <label>
          Name
          <input value={newName} onChange={(event) => setNewName(event.target.value)} required />
        </label>
        {error && (
          <p className="notice error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-end">
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button className="primary" disabled={saving || newName.trim() === name}>
            {saving ? "Renaming…" : "Rename"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
