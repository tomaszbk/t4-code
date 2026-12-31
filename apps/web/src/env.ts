// Preload installs desktopBridge before web code runs, so module-load detection is reliable.
export const isElectron = typeof window !== "undefined" && window.desktopBridge !== undefined;

/** Whether pages can render in the shell's own webviews. Electron can; T4 streams them from the server. */
export const hasNativeWebviews =
  typeof window !== "undefined" && window.desktopBridge?.preview !== undefined;
