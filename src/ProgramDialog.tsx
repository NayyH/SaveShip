import { useState } from "react";
import { pickProgram } from "./api";
import { Dialog } from "./Dialog";
import { ProgramList } from "./ProgramList";

interface Props {
  game: string;
  onChoose: (path: string) => void;
  onClose: () => void;
}

/** Lets the user choose the program of a game that is already in the library. */
export function ProgramDialog({ game, onChoose, onClose }: Props) {
  const [chosen, setChosen] = useState<string | null>(null);

  async function browse() {
    const path = await pickProgram();
    if (path) onChoose(path);
  }

  return (
    <Dialog className="choose-program" label={`Choose the program of ${game}`} onClose={onClose}>
      <h2>Choose the program of {game}</h2>
      <p className="muted">Start the game, press Refresh, then choose it here.</p>

      <ProgramList
        chosen={chosen}
        onChoose={(program) => setChosen(program.path)}
        onDoubleClick={(program) => onChoose(program.path)}
      />
      <p className="path muted selectable">{chosen ?? "Nothing chosen yet"}</p>

      <div className="dialog-end">
        <button className="left" onClick={() => void browse()}>
          Browse…
        </button>
        <button onClick={onClose}>Cancel</button>
        <button className="primary" disabled={!chosen} onClick={() => chosen && onChoose(chosen)}>
          Choose
        </button>
      </div>
    </Dialog>
  );
}
