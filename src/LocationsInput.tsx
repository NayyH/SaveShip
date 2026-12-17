import { useRef } from "react";
import { pickFolder } from "./api";

interface Props {
  locations: string[];
  onChange: (locations: string[]) => void;
  /** Locations that are known to have no saves in them on this PC. */
  empty?: string[];
}

/** A list of save locations that can be typed or chosen, with at least one line. */
export function LocationsInput({ locations, onChange, empty = [] }: Props) {
  const list = useRef<HTMLUListElement>(null);

  const change = (index: number, text: string) =>
    onChange(locations.map((old, other) => (other === index ? text : old)));

  async function browse(index: number) {
    const folder = await pickFolder("Choose a save folder");
    if (folder) change(index, folder);
  }

  function remove(index: number) {
    const others = locations.filter((_, other) => other !== index);
    onChange(others.length > 0 ? others : [""]);
  }

  function add() {
    onChange([...locations, ""]);
    // The new line is there after React has drawn it.
    setTimeout(() => list.current?.querySelector<HTMLElement>("li:last-child input")?.focus());
  }

  return (
    <>
      <ul className="locations" ref={list}>
        {locations.map((location, index) => (
          <li key={index}>
            <input
              aria-label={`Save location ${index + 1}`}
              type="text"
              spellCheck={false}
              autoComplete="off"
              placeholder="Type a location, or choose a folder"
              title={location || undefined}
              value={location}
              onChange={(event) => change(index, event.target.value)}
            />
            <button
              type="button"
              className="icon-button"
              aria-label={`Choose a folder for location ${index + 1}`}
              title="Choose a folder"
              onClick={() => void browse(index)}
            >
              <FolderIcon />
            </button>
            <button
              type="button"
              className="icon-button"
              aria-label={`Remove location ${index + 1}`}
              title="Remove"
              onClick={() => remove(index)}
            >
              <svg viewBox="0 0 24 24" width="18" height="18" stroke="currentColor" aria-hidden>
                <path d="M5 12h14" strokeWidth="2.4" strokeLinecap="round" />
              </svg>
            </button>
            {empty.includes(location) && <small>Nothing found here</small>}
          </li>
        ))}
      </ul>
      <button type="button" onClick={add}>
        Add location
      </button>
    </>
  );
}

export function FolderIcon() {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" aria-hidden>
      <path d="M3 6h6l2 2.5h10V19H3z" strokeWidth="2" strokeLinejoin="round" />
    </svg>
  );
}
