import { useState, type FormEvent } from "react";
import { addGame, pickFolder } from "./api";
import { Dialog } from "./Dialog";

interface Props {
  /** Filled in when adding a folder to a game that is already in the library. */
  initialName: string;
  knownNames: string[];
  onAdded: (name: string) => void;
  onClose: () => void;
}

export function AddGame({ initialName, knownNames, onAdded, onClose }: Props) {
  const [name, setName] = useState(initialName);
  const [path, setPath] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function browse() {
    const folder = await pickFolder("Choose the game's save folder");
    if (folder) setPath(folder);
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await addGame(name, path);
      onAdded(name.trim());
    } catch (reason) {
      setError(String(reason));
      setSaving(false);
    }
  }

  return (
    <Dialog className="add-game" label="Add a save folder" onClose={onClose}>
      <form onSubmit={(event) => void submit(event)}>
        <h2>Add a save folder</h2>
        <p className="muted">
          For games Ludusavi misses. If the game is already in your library, use the same name and
          the folder is added to what Ludusavi finds.
        </p>
        <label>
          Game name
          <input
            list="known-games"
            value={name}
            onChange={(event) => setName(event.target.value)}
            required
          />
        </label>
        <datalist id="known-games">
          {knownNames.map((known) => (
            <option key={known} value={known} />
          ))}
        </datalist>
        <label>
          Save folder
          <span className="with-button">
            <input
              aria-label="Save folder"
              value={path}
              onChange={(event) => setPath(event.target.value)}
              required
            />
            <button type="button" onClick={() => void browse()}>
              Browse
            </button>
          </span>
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
          <button className="primary" disabled={saving}>
            {saving ? "Adding…" : "Add folder"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
