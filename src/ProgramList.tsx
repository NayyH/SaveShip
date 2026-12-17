import { useCallback, useEffect, useState } from "react";
import { getRunningPrograms, type RunningProgram } from "./api";

interface Props {
  /** The path of the chosen program, or null. */
  chosen: string | null;
  onChoose: (program: RunningProgram) => void;
  onDoubleClick?: (program: RunningProgram) => void;
}

/** Everything that is running right now, to choose a game's program from. */
export function ProgramList({ chosen, onChoose, onDoubleClick }: Props) {
  /** Null while loading. */
  const [programs, setPrograms] = useState<RunningProgram[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [showHidden, setShowHidden] = useState(false);

  const load = useCallback(async () => {
    setPrograms(null);
    setError(null);
    try {
      setPrograms(await getRunningPrograms());
    } catch (reason) {
      setError(String(reason));
    }
  }, []);

  useEffect(() => void load(), [load]);

  const words = search.trim().toLowerCase();
  const visible = (programs ?? []).filter(
    ({ path, title }) =>
      (showHidden || title !== null) && `${path} ${title ?? ""}`.toLowerCase().includes(words),
  );

  return (
    <div className="program-list">
      <div className="tools">
        <input
          type="search"
          placeholder="Search programs"
          aria-label="Search programs"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
        <button disabled={programs === null && !error} onClick={() => void load()}>
          Refresh
        </button>
      </div>
      <label className="check">
        <input
          type="checkbox"
          checked={showHidden}
          onChange={(event) => setShowHidden(event.target.checked)}
        />
        Show programs without a window
      </label>

      <div className="programs">
        <div className="columns" aria-hidden>
          <span>Program</span>
          <span>Window</span>
        </div>
        {error ? (
          <p role="alert">{error}</p>
        ) : programs === null ? (
          <p role="status">Looking for running programs…</p>
        ) : visible.length === 0 ? (
          <p role="status">No programs found.</p>
        ) : (
          <ul>
            {visible.map((program) => (
              <li key={program.path}>
                <label title={program.path} onDoubleClick={() => onDoubleClick?.(program)}>
                  <input
                    type="radio"
                    name="program"
                    checked={program.path === chosen}
                    onChange={() => onChoose(program)}
                  />
                  {program.icon ? <img src={program.icon} alt="" /> : <span className="no-icon" />}
                  <span className="name">{program.name}</span>
                  <span className="title">{program.title}</span>
                </label>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}
