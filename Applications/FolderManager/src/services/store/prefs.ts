// Per-viewer UI preferences; storage can be blocked, so every access is guarded.
export function readPref(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch (e) {
    console.warn("Preference unavailable", e);
    return null;
  }
}

// Every "Don't show again" lives here, so Reset preferences brings all the warnings back.
export const WARNING_SKIPS = { automation: "fm.automationWarningSkipped", run: "fm.runWarningSkipped", reorder: "fm.reorderWarningSkip" };

export function savePref(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch (e) {
    console.warn("Preference not saved", e);
  }
}

export const showWarningsAgain = (): void => Object.values(WARNING_SKIPS).forEach((key) => savePref(key, ""));
