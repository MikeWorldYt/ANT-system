// Picks what this webview mounts: the dictionary editor, a properties window, the transfer panel or the menu popup when the backend opened one, the main window otherwise.
import type { PropertiesTarget } from "./components/windows/properties-window";

declare global {
  interface Window {
    __DICTIONARY__?: string[];
    __PROPERTIES__?: PropertiesTarget;
    __TRANSFER__?: boolean;
    __MENU_POPUP__?: boolean;
  }
}

const folder = window.__DICTIONARY__;
const properties = window.__PROPERTIES__;
// Only the main window loads a storage, so the other windows drop the splash at once.
if (folder || properties || window.__TRANSFER__ || window.__MENU_POPUP__) document.getElementById("splash")?.remove();
if (folder) void import("./components/windows/dictionary-editor").then((m) => m.mountDictionaryEditor(folder));
else if (properties) void import("./components/windows/properties-window").then((m) => m.mountPropertiesWindow(properties));
else if (window.__TRANSFER__) void import("./components/organisms/transfer/transfer-window").then((m) => m.mountTransferWindow());
else if (window.__MENU_POPUP__) void import("./components/organisms/menus/menu-popup-window").then((m) => m.mountMenuPopup());
else void import("./main");

export {};
