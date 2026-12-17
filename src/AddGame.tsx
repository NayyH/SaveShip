import { useState, type FormEvent } from "react";
import { addGame, setProgram, type RunningProgram } from "./api";
import { Dialog } from "./Dialog";
import { LocationsInput } from "./LocationsInput";
import { ProgramList } from "./ProgramList";

interface Props {
  knownNames: string[];
  onAdded: (name: string) => void;
  onClose: () => void;
}

export function AddGame({ knownNames, onAdded, onClose }: Props) {
  const [name, setName] = useState("");
  const [locations, setLocations] = useState([""]);
  const [program, setChosenProgram] = useState<RunningProgram | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function chooseProgram(chosen: RunningProgram) {
    setChosenProgram(chosen);
    // Without a known game, the window's title is usually the game's name.
    setName(chosen.game ?? (chosen.title?.trim() || chosen.name.replace(/\.exe$/i, "")));
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await addGame(name, locations);
      if (program) await setProgram(name.trim(), program.path);
      onAdded(name.trim());
    } catch (reason) {
      setError(String(reason));
      setSaving(false);
    }
  }

  return (
    <Dialog className="add-game" label="Add a game" onClose={onClose}>
      <h2>Add a game</h2>
      <p className="muted">
        For games Ludusavi misses. Open the game, press Refresh, then choose it here. Or just enter
        its name below.
      </p>
      <ProgramList chosen={program?.path ?? null} onChoose={chooseProgram} />
      <form onSubmit={(event) => void submit(event)}>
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
        <h3>Save locations</h3>
        <LocationsInput locations={locations} onChange={setLocations} />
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
            {saving ? "Adding…" : "Add game"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
