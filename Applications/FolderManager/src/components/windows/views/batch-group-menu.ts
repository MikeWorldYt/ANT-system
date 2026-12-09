// The menu of a batch group's header: where its files go, what the new folder is called, and its ticks.
import { closingItem, menuItem, separator } from "../../molecules/menu";
import { openMenuWith } from "../../organisms/menus/context-menu";
import { isOverridden, openGroupFolder, resetGroup, sendGroup } from "../../../hooks/automations/batch-group-actions";
import { canRename, groupTitle, type BatchGroup } from "../../../hooks/automations/batch-groups";
import type { BatchRow } from "./batch-row";
import type { GroupEditor } from "./batch-group-rename";

export interface GroupMenu {
  group: BatchGroup;
  rows: BatchRow[];
  editor: GroupEditor;
  shut: boolean;
  flip(): void;
}

export function groupMenu({ group, rows, editor, shut, flip }: GroupMenu, x: number, y: number): void {
  openMenuWith(
    (close) => {
      const action = closingItem(close);
      // Closed without handing the focus back, which would end the edit at once.
      const rename = menuItem("Rename", "menuitem", canRename(group), () => {
        close(false);
        editor.start(group);
      });
      const send = action("Change destination…", !group.mixed, () => void sendGroup(group));
      if (group.mixed) rename.title = send.title = "Two dictionary entries fill this group; edit them in the dictionary";
      else if (!canRename(group)) rename.title = "Only a folder the run creates can be renamed here";
      const reset = isOverridden(group) ? [action("Reset", true, () => void resetGroup(group))] : [];
      const open = group.exists ? [action("Open folder location", true, () => openGroupFolder(group))] : [];
      // The larger side decides, as in the tiles' menu: mostly ticked offers Deselect, otherwise Select; a tie selects.
      const tick = rows.filter((r) => r.box.checked).length * 2 <= rows.length;
      const all = action(tick ? "Select" : "Deselect", true, () =>
        rows.forEach((r) => {
          r.box.checked = tick;
          // The row, its tile, the group box and the header box all follow the change event.
          r.box.dispatchEvent(new Event("change"));
        }),
      );
      const fold = action(shut ? "Expand" : "Collapse", true, flip);
      const edits = [rename, send, ...reset, ...open];
      return { items: [...edits, all, fold], subs: [], content: [...edits, separator(), all, fold] };
    },
    groupTitle(group),
    x,
    y,
    () => editor.focusToggle(group.key),
  );
}
