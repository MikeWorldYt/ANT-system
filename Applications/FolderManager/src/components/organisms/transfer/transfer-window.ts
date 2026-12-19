// Mounts the stack of transfer cards as the whole of its own see-through window, in the user's accent color and Text size.
import "../../../styles/index.css";
import { followAppearance } from "../../../hooks/appearance";
import { reportError } from "../bars/status-line";
import { installTransferList, type TransferList } from "./transfer-list";

export async function mountTransferWindow(): Promise<void> {
  const app = document.querySelector<HTMLDivElement>("#app");
  if (!app) throw new Error("Missing #app mount point");
  document.documentElement.classList.add("transfer-window");
  let list: TransferList | null = null;
  // The look comes first, so the window is sized for the saved Text size from its first frame.
  await followAppearance(() => list?.refit()).catch((e: unknown) => reportError("warning", e, "Window appearance"));
  list = installTransferList(app);
}
