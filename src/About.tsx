import { Dialog } from "./Dialog";
import ludusaviLicense from "./ludusavi-license.txt?raw";

export function About({ onClose }: { onClose: () => void }) {
  return (
    <Dialog label="About SaveShip" onClose={onClose}>
      <h2>About SaveShip</h2>
      <p>
        SaveShip finds, backs up and restores saves with Ludusavi 0.31.0, made by Matthew T.
        Kennerly and used under the MIT license.
      </p>
      <p className="selectable">https://github.com/mtkennerly/ludusavi</p>
      <p>Posters come from Steam and, if you add an API key, from SteamGridDB.</p>
      <pre className="selectable">{ludusaviLicense}</pre>
      <form method="dialog" className="dialog-end">
        <button>Close</button>
      </form>
    </Dialog>
  );
}
