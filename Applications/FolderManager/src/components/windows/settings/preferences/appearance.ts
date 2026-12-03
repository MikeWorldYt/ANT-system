// Appearance page: theme, accent color, text size, window transparency and side panel layout.
import { changeSetting } from "../../../../hooks/ops";
import { quickActionsShown, setQuickActionsShown } from "../../../../services/store/side-layout";
import { extensionsShown, hiddenItemsShown, setExtensionsShown, setHiddenItemsShown } from "../../../../services/store/view-prefs";
import { relistLevels } from "../../../../hooks/ops";
import { animationsOn, setAnimationsOn } from "../../../../services/motion";
import { state, type AccentId, type TextSize, type Theme, type WindowEffect } from "../../../../services/store/state";
import { ACCENTS, applyAppearance } from "../../../../hooks/appearance";
import { rangeControl } from "../../../atoms/range";
import { selectControl } from "../../../atoms/select";
import { switchControl } from "../../../atoms/switch";
import { segControl } from "../../../molecules/choice-group";
import { colorControl } from "../../../molecules/color-choice";
import type { SettingsPage } from "../page";
import { railEditor } from "./rail-editor";

// The window follows the slider as it moves; the value is saved when it is let go, and the look goes back if that fails.
function percentControl(key: "transparency" | "panelOpacity", label: string, min: number): HTMLElement {
  let saved = state.settings[key];
  const show = (value: number) => {
    state.settings[key] = value;
    applyAppearance();
  };
  const save = async (value: number) => {
    if (await changeSetting(key, value)) saved = value;
    else show(saved);
  };
  return rangeControl(label, saved, min, show, (value) => void save(value));
}

export const appearancePage: SettingsPage = {
  id: "appearance",
  group: "Preferences",
  title: "Appearance",
  icon: "pageAppearance",
  rows: () => [
    {
      title: "Theme",
      control: () =>
        segControl<Theme>(
          "Theme",
          [
            ["system", "System"],
            ["light", "Light"],
            ["dark", "Dark"],
          ],
          state.settings.theme,
          (value) => void changeSetting("theme", value),
        ),
    },
    {
      title: "Accent color",
      description: "Used for buttons, titles and active states",
      control: () => colorControl<AccentId>("Accent color", ACCENTS, state.settings.accent, (value) => void changeSetting("accent", value)),
    },
    {
      title: "Icon color",
      description: "Used for folder and project icons",
      control: () => colorControl<AccentId>("Icon color", ACCENTS, state.settings.iconColor, (value) => void changeSetting("iconColor", value)),
    },
    {
      title: "Background",
      description: "What shows behind the window when Transparency is above 0%. Acrylic may lag while dragging on Windows 10.",
      control: () =>
        segControl<WindowEffect>(
          "Background",
          [
            ["none", "Sharp"],
            ["blur", "Blur"],
            ["acrylic", "Acrylic"],
          ],
          state.settings.windowEffect,
          (value) => void changeSetting("windowEffect", value),
        ),
    },
    {
      title: "Transparency",
      description: "How much of the desktop shows through the workspace",
      control: () => percentControl("transparency", "Transparency", 0),
    },
    {
      title: "Panel opacity",
      description: "How much more opaque panels, menus and dialogs are than the workspace",
      control: () => percentControl("panelOpacity", "Panel opacity", 10),
    },
    {
      title: "Text size",
      control: () =>
        selectControl<TextSize>(
          "Text size",
          [
            ["small", "Small"],
            ["medium", "Medium"],
            ["large", "Large"],
          ],
          state.settings.textSize,
          (value) => void changeSetting("textSize", value),
        ),
    },
    {
      title: "Hidden items",
      description: "Show hidden, system and dot files, faded",
      control: () =>
        switchControl("Show hidden items", hiddenItemsShown(), async (on) => {
          setHiddenItemsShown(on);
          await relistLevels(null);
          return true;
        }),
    },
    {
      title: "File name extensions",
      description: "Show the extension at the end of file names",
      control: () =>
        switchControl("Show file name extensions", extensionsShown(), (on) => {
          setExtensionsShown(on);
          return Promise.resolve(true);
        }),
    },
    {
      title: "Animations",
      description: "Animate panels, lists and menus as they open",
      control: () =>
        switchControl("Show animations", animationsOn(), (on) => {
          setAnimationsOn(on);
          return Promise.resolve(true);
        }),
    },
    {
      title: "Quick actions",
      description: "Show Open and favorite in the expanded side panel",
      control: () =>
        switchControl("Show quick actions in the side panel", quickActionsShown(), (on) => {
          setQuickActionsShown(on);
          return Promise.resolve(true);
        }),
    },
    {
      title: "Side panel",
      description: "Choose which buttons shows, drag for change their order",
      control: railEditor,
    },
  ],
};
