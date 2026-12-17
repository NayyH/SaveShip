import { useEffect, useRef, useState, type FormEvent } from "react";
import { SORT_LABELS, type Sort } from "./filters";
import { FolderIcon } from "./LocationsInput";

interface Props {
  backupFolder: string | null;
  /** False while something is running that needs the backup folder to stay the same. */
  canChangeFolder: boolean;
  sort: Sort;
  listView: boolean;
  showExcluded: boolean;
  onBackupFolder: (folder: string) => void;
  onChooseFolder: () => void;
  onSort: (sort: Sort) => void;
  onListView: (listView: boolean) => void;
  onShowExcluded: (show: boolean) => void;
}

/** Where the backups go, and how the library is shown. */
export function ViewBar(props: Props) {
  return (
    <section className="view-bar" aria-label="Backup folder and view">
      <BackupFolder {...props} />
      <label>
        Sort by
        <select value={props.sort} onChange={(event) => props.onSort(event.target.value as Sort)}>
          {Object.entries(SORT_LABELS).map(([sort, label]) => (
            <option key={sort} value={sort}>
              {label}
            </option>
          ))}
        </select>
      </label>
      <label>
        <input
          type="checkbox"
          checked={props.listView}
          onChange={(event) => props.onListView(event.target.checked)}
        />
        Text-only list
      </label>
      <label>
        <input
          type="checkbox"
          checked={props.showExcluded}
          onChange={(event) => props.onShowExcluded(event.target.checked)}
        />
        Show Excluded Games
      </label>
    </section>
  );
}

function BackupFolder({ backupFolder, canChangeFolder, onBackupFolder, onChooseFolder }: Props) {
  /** What is being typed, or null when nothing is. */
  const [typed, setTyped] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);

  // Typing scrolls a long path to its end. Show the start again afterwards.
  useEffect(() => {
    if (typed === null && input.current) input.current.scrollLeft = 0;
  }, [typed, backupFolder]);

  // Only Enter saves it, so a half-typed folder is never used.
  function submit(event: FormEvent) {
    event.preventDefault();
    // Windows puts quotes around a path when you use "Copy as path".
    const folder = typed?.trim().replace(/^"(.*)"$/, "$1");
    setTyped(null);
    input.current?.blur();
    if (folder && folder !== backupFolder) onBackupFolder(folder);
  }

  return (
    <form className="backup-folder" onSubmit={submit}>
      <label>
        Back up to
        <input
          ref={input}
          type="text"
          spellCheck={false}
          autoComplete="off"
          placeholder="Not chosen yet"
          title={backupFolder ?? undefined}
          value={typed ?? backupFolder ?? ""}
          disabled={!canChangeFolder}
          onChange={(event) => setTyped(event.target.value)}
          onBlur={() => setTyped(null)}
          onKeyDown={(event) => {
            if (event.key === "Escape") setTyped(null);
          }}
        />
      </label>
      <button
        type="button"
        className="icon-button"
        aria-label="Choose the backup folder"
        title="Choose the backup folder"
        disabled={!canChangeFolder}
        onClick={onChooseFolder}
      >
        <FolderIcon />
      </button>
    </form>
  );
}
