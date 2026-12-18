# Worknodes

## Names and numbers
- A worknode (WKB) is a project folder: a tracker, a number and a title, `PJ.001_Web`. Trackers: `PJ.` project, `PR.` practice, `HW.` homework, `CR.` course, `TK.` task.
- Each folder counts its own worknodes per tracker: the next number follows the highest among the siblings, at the width they use (`PJ.051` then `PJ.052`). `add_worknode` numbers it; never type one.
- A worknode moved into another folder continues that folder's count.
- `set_type` makes a folder a NODE or a WKB.

## Creating one
- When the user names a project but not its folder ("a school project called Fireball"), call `suggest_worknode_parent` with the name and the user's words as `hint`. It changes nothing and answers up to 3 parent nodes with a reason each, the owner the hint names (or `unknown`) and the owners the storage already uses.
- Show the picks and the owner to the user and wait for their choice; never create on a guess. A new client the storage does not know yet is fine: use the name the user gives.
- Then `add_worknode` with the chosen `parent`, the `name` and, if the user gave one, `owner`. Without `owner` it keeps the node's Outcomes default owner, else `unknown`.

## Details
- `set_status`: `in-progress` (the default when unset), `for-review`, `hold`, `done`. It only writes the status; it does not deliver the output (see Closing).
- `set_owner`: who the work is for, up to 100 characters.
- `set_output`: the folder or file inside the worknode that is its deliverable, e.g. `render`; null clears it. It must exist inside the worknode.
- `set_tags`: replaces the worknode's tags (e.g. `["plans", "california"]`); they are lowercased, trimmed and deduped, and an empty list clears them. Search them with `tag:`.
- `set_favorite` stars it in the sidebar, `set_important` marks it, `set_board` places it in the task board's columns and order, `hide` takes it out of lists and search.

## Outcomes
- `00.<Title>` (type OUT) next to worknodes is the level's Outcomes folder; its title can change, its id cannot.
- `set_outcome_default` sets what each new worknode of the node starts with, on the node or its `00.` folder: `key` output, status, owner or template; null clears it. A `status` of `none` means no status.

## Closing
- `close_worknode` does what finishing a worknode does in the app: sets status `done` (`markDone: false` skips it) and moves the output into `(date)_<Title>` inside the Outcomes beside it, leaving a shortcut behind. `date` is yy-mm-dd, today by default.
- It needs an output (`set_output`); with `all: true` the whole worknode is delivered instead. Without either it is refused with nothing changed.
- A done worknode whose output was never delivered cannot be deleted: `delete` is refused until `close_worknode` runs. Pass `discardOutput` only after the user agreed.
- `restore_output` undoes it: copies the delivery back, drops the shortcut and leaves the Outcomes copy; `status` reopens the worknode in the same call.

## Templates
- `add_worknode` fills the new worknode from the Outcomes default template. Its `template` (a folder name in `ANT.TEMPLATES`) is copied on top of that, never overwriting a file; an unknown name is refused before anything is created.
- The tracker and number come from the default template, so a template of another tracker is copied anyway and the result warns.
- `create_template` makes a new `ANT.TEMPLATES` folder named `<tracker>.<Title>`. `identifier` is PJ, PR, HW, CR or TK; `description` stays in its own `.ant`.
- `from` (relParts of a finished worknode) seeds it with that worknode's folders and files, never its `.ant`, and defaults the identifier to its tracker. Without `from` the template starts empty and `identifier` is required.
- A taken name is refused. Use the result's `relParts` as `add_worknode`'s `template` (the folder name).

## Plain folders inside a worknode
- A worknode keeps working folders as the user names them, without an id and untracked by the tree: `assets/kit`, `render`. Make them with `add_folder`; `add_node` would give an id.
- Files move into them with `move_files` (see ant://guide/files).
