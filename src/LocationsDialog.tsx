import { useEffect, useState, type FormEvent } from "react";
import {
  getSaveLocations,
  resetSaveLocations,
  setSaveLocations,
  type SaveLocations,
} from "./api";
import { Dialog } from "./Dialog";
import { LocationsInput } from "./LocationsInput";

interface Props {
  game: string;
  onSaved: () => void;
  onClose: () => void;
}

/** Changes where SaveShip looks for a game's saves. */
export function LocationsDialog({ game, onSaved, onClose }: Props) {
  /** What was saved before, or null while that is being read. */
  const [known, setKnown] = useState<SaveLocations | null>(null);
  const [locations, setLocations] = useState<string[]>([]);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getSaveLocations(game).then(
      (known) => {
        setKnown(known);
        const texts = known.locations.map((location) => location.text);
        setLocations(texts.length > 0 ? texts : [""]);
      },
      (reason) => setError(String(reason)),
    );
  }, [game]);

  async function save(action: () => Promise<void>) {
    setSaving(true);
    setError(null);
    try {
      await action();
      onSaved();
    } catch (reason) {
      setError(String(reason));
      setSaving(false);
    }
  }

  function submit(event: FormEvent) {
    event.preventDefault();
    void save(() => setSaveLocations(game, locations));
  }

  const title = `Save locations of ${game}`;
  const empty = known?.locations.filter((location) => !location.found);

  return (
    <Dialog className="edit-locations" label={title} onClose={onClose}>
      <h2>{title}</h2>
      <p className="muted">Each one can be a folder, a file or a registry key.</p>
      <form onSubmit={submit}>
        {known ? (
          <LocationsInput
            locations={locations}
            onChange={setLocations}
            empty={empty?.map((location) => location.text)}
          />
        ) : (
          !error && <p className="muted">Loading…</p>
        )}
        {error && (
          <p className="notice error selectable" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-end">
          {known?.canReset && (
            <button
              type="button"
              className="left"
              title="Go back to the locations Ludusavi knows"
              disabled={saving}
              onClick={() => void save(() => resetSaveLocations(game))}
            >
              Reset
            </button>
          )}
          <button type="button" onClick={onClose}>
            Cancel
          </button>
          <button className="primary" disabled={saving || !known}>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
