import { useEffect, useState, type FormEvent } from "react";
import {
  getSettings,
  pickFolder,
  saveSettings,
  setEmulatorFolders,
  setStartWithWindows,
  type Platform,
  type Settings,
} from "./api";
import { Dialog } from "./Dialog";

const KEEP_CHOICES = [5, 10, 20, 50, 100];

const PLATFORMS: [Platform, string][] = [
  ["epic", "Epic"],
  ["gog", "GOG"],
  ["origin", "Origin / EA"],
  ["steam", "Steam"],
  ["uplay", "Uplay"],
];

interface Props {
  /** Asks for a folder and saves it. */
  onChooseFolder: () => Promise<void>;
  /** False while a backup or a restore is running. */
  canExport: boolean;
  onExport: () => void;
  onKeyChanged: () => void;
  /** Called after a change that the library shows too. */
  onCloudChanged: () => void;
  /** Called after an emulator folder was added or removed, so the library can be rescanned. */
  onEmulatorFoldersChanged: () => void;
  onShowAbout: () => void;
  onClose: () => void;
}

/** Every change is saved right away, except the API key, which is checked first. */
export function SettingsDialog(props: Props) {
  const { onChooseFolder, canExport, onExport } = props;
  const { onKeyChanged, onCloudChanged, onEmulatorFoldersChanged, onShowAbout, onClose } = props;
  const [settings, setSettings] = useState<Settings | null>(null);
  const [key, setKey] = useState("");
  const [keyStatus, setKeyStatus] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getSettings()
      .then((loaded) => {
        setSettings(loaded);
        setKey(loaded.steamgriddbKey);
      })
      .catch((reason) => setError(String(reason)));
  }, []);

  /** Runs a change, then shows what is really saved. Returns whether it worked. */
  async function apply(change: () => Promise<unknown>): Promise<boolean> {
    setSaving(true);
    setError(null);
    let worked = true;
    try {
      await change();
    } catch (reason) {
      setError(String(reason));
      worked = false;
    }
    await getSettings().then(setSettings, (reason) => setError(String(reason)));
    setSaving(false);
    return worked;
  }

  async function saveKey(event: FormEvent) {
    event.preventDefault();
    if (!settings) return;
    setKeyStatus("Checking the key…");
    const worked = await apply(() => saveSettings({ ...settings, steamgriddbKey: key }));
    setKeyStatus(worked ? (key.trim() ? "Key saved. Looking for posters." : "Key removed.") : null);
    if (worked) onKeyChanged();
  }

  if (!settings) {
    return (
      <Dialog className="settings" label="Settings" onClose={onClose} easyClose>
        <h2>Settings</h2>
        <p role="status">{error ?? "Loading…"}</p>
      </Dialog>
    );
  }

  const change = (part: Partial<Settings>) =>
    apply(() => saveSettings({ ...settings, ...part }));

  async function changeCloud(part: Partial<Settings>) {
    if (await change(part)) onCloudChanged();
  }

  async function changeEmulatorFolders(folders: string[]) {
    if (await apply(() => setEmulatorFolders(folders))) onEmulatorFoldersChanged();
  }

  async function addEmulatorFolder() {
    const folder = await pickFolder("Choose a folder where an emulator keeps saves");
    if (folder && settings) await changeEmulatorFolders([...settings.emulatorFolders, folder]);
  }

  // Keep showing a number that was set in the file by hand.
  const keepChoices = [...new Set([...KEEP_CHOICES, settings.keepBackups])].sort((a, b) => a - b);

  return (
    <Dialog className="settings" label="Settings" onClose={onClose} easyClose>
      <h2>Settings</h2>
      {error && (
        <p className="notice error" role="alert">
          {error}
        </p>
      )}

      <h3>Backups</h3>
      <div className="setting">
        <span className="grow">
          Backup folder
          <small className="selectable">{settings.backupFolder ?? "Not chosen yet"}</small>
        </span>
        <button disabled={saving} onClick={() => void apply(onChooseFolder)}>
          {settings.backupFolder ? "Change" : "Choose folder"}
        </button>
      </div>
      <div className="setting">
        <span className="grow">Export backups to a zip file</span>
        <button disabled={saving || !canExport || !settings.backupFolder} onClick={onExport}>
          Export
        </button>
      </div>
      <label className="setting">
        <span className="grow">Backups to keep for each game</span>
        <select
          value={settings.keepBackups}
          disabled={saving}
          onChange={(event) => void change({ keepBackups: Number(event.target.value) })}
        >
          {keepChoices.map((count) => (
            <option key={count}>{count}</option>
          ))}
        </select>
      </label>
      <Toggle
        label="Do not back up games with cloud support on these platforms:"
        checked={settings.skipCloudGames}
        disabled={saving}
        onChange={(skipCloudGames) => void changeCloud({ skipCloudGames })}
      />
      <div className="platforms" role="group" aria-label="Platforms">
        {PLATFORMS.map(([platform, label]) => (
          <label key={platform} className="check">
            <input
              type="checkbox"
              checked={settings.cloudPlatforms[platform]}
              disabled={saving || !settings.skipCloudGames}
              onChange={(event) => {
                const checked = event.target.checked;
                const cloudPlatforms = { ...settings.cloudPlatforms, [platform]: checked };
                void changeCloud({ cloudPlatforms });
              }}
            />
            {label}
          </label>
        ))}
      </div>

      <h3>Emulator save folders</h3>
      {settings.emulatorFolders.map((folder) => (
        <div key={folder} className="setting">
          <span className="grow selectable">{folder}</span>
          <button
            disabled={saving}
            onClick={() => {
              const left = settings.emulatorFolders.filter((other) => other !== folder);
              void changeEmulatorFolders(left);
            }}
          >
            Remove
          </button>
        </div>
      ))}
      <div className="setting">
        <span className="grow">Add a folder where an emulator keeps saves</span>
        <button disabled={saving} onClick={() => void addEmulatorFolder()}>
          Add folder
        </button>
      </div>

      <h3>Automatic backups</h3>
      <Toggle
        label="Back up a game after it closes"
        checked={settings.autoBackup}
        disabled={saving}
        onChange={(autoBackup) => void change({ autoBackup })}
      />
      <Toggle
        label="Back up every game once a day"
        checked={settings.dailyBackup}
        disabled={saving}
        onChange={(dailyBackup) => void change({ dailyBackup })}
      />
      <Toggle
        label="Show a notification after an automatic backup"
        checked={settings.notify}
        disabled={saving}
        onChange={(notify) => void change({ notify })}
      />
      <Toggle
        label="Start with Windows"
        checked={settings.startWithWindows}
        disabled={saving}
        onChange={(enabled) => void apply(() => setStartWithWindows(enabled))}
      />

      <h3>Posters</h3>
      <form className="setting" onSubmit={(event) => void saveKey(event)}>
        <label className="grow">
          SteamGridDB API key
          <input
            type="password"
            autoComplete="off"
            value={key}
            onChange={(event) => {
              setKey(event.target.value);
              setKeyStatus(null);
            }}
          />
        </label>
        <button disabled={saving || key.trim() === settings.steamgriddbKey}>Save key</button>
      </form>
      {keyStatus && (
        <p className="muted" role="status">
          {keyStatus}
        </p>
      )}

      <div className="dialog-end">
        <button onClick={onShowAbout}>About and licenses</button>
      </div>
    </Dialog>
  );
}

interface ToggleProps {
  label: string;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}

function Toggle({ label, checked, disabled, onChange }: ToggleProps) {
  return (
    <label className="setting">
      <span className="grow">{label}</span>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
    </label>
  );
}
