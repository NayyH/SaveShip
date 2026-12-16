import {
  countFilters,
  FILES_LABELS,
  NO_FILTERS,
  SORT_LABELS,
  SOURCE_LABELS,
  STATUS_LABELS,
  type Filters,
  type Sort,
} from "./filters";

interface Props {
  filters: Filters;
  sort: Sort;
  listView: boolean;
  /** False when the backup folder can't be read, so nothing is known about backups. */
  backupsKnown: boolean;
  onFilters: (filters: Filters) => void;
  onSort: (sort: Sort) => void;
  onListView: (listView: boolean) => void;
}

export function FilterPanel(props: Props) {
  const { filters, sort, listView, backupsKnown, onFilters } = props;

  return (
    <section className="filters" aria-label="Filter and sort">
      <Choice label="Sort by" labels={SORT_LABELS} value={sort} onChange={props.onSort} />
      <Choice
        label="Backup"
        labels={STATUS_LABELS}
        value={filters.status}
        disabled={!backupsKnown}
        onChange={(status) => onFilters({ ...filters, status })}
      />
      <Choice
        label="Source"
        labels={SOURCE_LABELS}
        value={filters.source}
        onChange={(source) => onFilters({ ...filters, source })}
      />
      <Choice
        label="Save files"
        labels={FILES_LABELS}
        value={filters.files}
        onChange={(files) => onFilters({ ...filters, files })}
      />
      <label className="check">
        <input
          type="checkbox"
          checked={listView}
          onChange={(event) => props.onListView(event.target.checked)}
        />
        Text-only list
      </label>
      {countFilters(filters) > 0 && (
        <button onClick={() => onFilters(NO_FILTERS)}>Clear filters</button>
      )}
    </section>
  );
}

interface ChoiceProps<T extends string> {
  label: string;
  labels: Record<T, string>;
  value: T;
  disabled?: boolean;
  onChange: (value: T) => void;
}

/** A menu with one option for each entry in `labels`. */
function Choice<T extends string>({ label, labels, value, disabled, onChange }: ChoiceProps<T>) {
  return (
    <label className="choice">
      {label}
      <select
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value as T)}
      >
        {(Object.keys(labels) as T[]).map((key) => (
          <option key={key} value={key}>
            {labels[key]}
          </option>
        ))}
      </select>
    </label>
  );
}
