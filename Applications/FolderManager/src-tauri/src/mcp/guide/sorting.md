# Sorting

The natural route a file takes from intake to its place. Follow it in order; when a step is unclear, leave the file in its review folder and ask.

## Levels
- 0 Intake: Downloads, Documents, Desktop; `ANT.RECORDINGS` and `ANT.SCREENSHOTS` act as intake too.
- 1 Main node (category): `100.`, `200.`… Refuses loose files.
- 2 Area: `01.`, `02.` inside a category. Refuses loose files.
- 3 Node with the `data` flag, or a worknode.
- `ANT.TEMPLATES` is a general resource outside the levels.

## 1. Intake to the category
- Files go to the category's `REV.*`, or straight to the area's `REV.*` when the area is clear.
- Recordings and screenshots go to the category's `REC.*` / `SS.*`.
- `move_files` can name a support folder as the destination. A missing one is made first with `add_support`.
- An unreadable download name: `rename_download` first.

## 2. Category to area
- Each support folder passes down to the area's same kind: `REV.*` to `REV.*`, `REC.*`/`SS.*` to `REC.*`/`SS.*`, `RES.*` to `RES.*`.
- A new area comes with `REV.*`, `REC.*` and `SS.*`; older areas or a missing `RES.*` need `add_support` before passing files down.

## 3. Area to level 3
- Whatever sits in the area's `REV.*`, `REC.*`/`SS.*` or `RES.*` ends one of two ways:
  - kept: into a level 3 `data` node (`set_data_flag` makes a node one);
  - used by a project: becomes an asset of a worknode.
- Not clear: stays in the review folder.

## 4. Worknode
- A new worknode starts from an `ANT.TEMPLATES` template: the node's Outcomes default (`set_outcome_default`) or `add_worknode` with `template`.
- When it is done, before it is deleted:
  - deliverables go to the level's Outcomes `00.*` with `close_worknode` (it also sets the worknode done); `delete` is refused until then;
  - assets worth keeping go to a level 3 node beside it (not an outcome);
  - reusable assets go up to the area's `RES.*`, and from there to the category's.
- The rest of the worknode is the user's call; never delete it unasked.

## Rules
- `RES.*` and templates are copied (`copy_files`), never moved out; they may also be the destination of a copy.
- Name areas by discipline (`01.Development`), not by company.
