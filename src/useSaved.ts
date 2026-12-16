import { useState } from "react";

/** Like `useState` for one of a few words, but it remembers the choice between launches. */
export function useSaved<T extends string>(key: string, choices: readonly T[], first: T) {
  const [value, setValue] = useState<T>(() => {
    const saved = localStorage.getItem(key);
    return choices.find((choice) => choice === saved) ?? first;
  });

  function save(next: T) {
    localStorage.setItem(key, next);
    setValue(next);
  }

  return [value, save] as const;
}
