/**
 * T4's desktop shell for T3's web client. Electron's preload installs `window.desktopBridge`
 * before any app code runs; T4 has no preload, so this module does it as the first import of
 * main.tsx. The Go side is bootstrap.go and desktop_bridge.go.
 *
 * Keep it free of runtime imports: everything else reads the bridge while it loads.
 */
import type {
  DesktopBridge,
  DesktopSnapShotState,
  DesktopUpdateState,
  DesktopWslState,
} from "@t3tools/contracts/ipc";
import type { ClientSettings } from "@t3tools/contracts/settings";

interface T4Bootstrap {
  readonly platform: string;
  readonly dmabufDisabled?: boolean;
  readonly branding: ReturnType<DesktopBridge["getAppBranding"]>;
  readonly localBootstraps: ReadonlyArray<{
    readonly id: string;
    readonly label: string;
    readonly httpBaseUrl: string;
    readonly wsBaseUrl: string;
    readonly bearerToken?: string;
    readonly environmentId?: string;
  }>;
  readonly savedServers: ReadonlyArray<{
    readonly id: string;
    readonly label: string;
    readonly baseUrl: string;
    readonly token: string;
    readonly isLocal: boolean;
  }>;
  readonly hostEnvironmentId?: string;
  readonly nativeAnnotateAvailable: boolean;
  readonly clientSettings: unknown;
  readonly zoom: number;
  readonly systemLocale?: string;
  readonly preferredLanguages?: ReadonlyArray<string>;
}

declare global {
  interface Window {
    /** Android's Back. "home" leaves T4; anything else was dealt with here. */
    t4Back?: () => "handled" | "home";
  }
}

interface WailsRuntime {
  readonly Call: { ByName: (name: string, ...args: unknown[]) => Promise<unknown> };
  readonly Events: {
    On: (name: string, listener: (event: { readonly data: unknown }) => void) => () => void;
  };
}

const settingsDecoder = async () => {
  const [{ ClientSettingsSchema }, Schema] = await Promise.all([
    import("@t3tools/contracts/settings"),
    import("effect/Schema"),
  ]);
  return Schema.decodeUnknownSync(ClientSettingsSchema);
};
let decoder: ReturnType<typeof settingsDecoder> | undefined;

const EMPTY_BOOTSTRAP: T4Bootstrap = {
  platform: "",
  // oxlint-disable-next-line t3code/no-untranslated-copy -- stageLabel is a fixed IPC literal.
  branding: { baseName: "T4", stageLabel: "Beta", displayName: "T4" },
  localBootstraps: [],
  savedServers: [],
  nativeAnnotateAvailable: false,
  clientSettings: null,
  zoom: 1,
};

const insideWails = () =>
  window.location.protocol === "wails:" || window.location.hostname === "wails.localhost";

/** `null` outside T4, such as in a dev server or a test, where T3 runs as its own web app. */
function readBootstrap(): T4Bootstrap | null {
  try {
    const request = new XMLHttpRequest();
    request.open("GET", "/__t4_bootstrap.json", false);
    request.send();
    if (request.status === 200) {
      return { ...EMPTY_BOOTSTRAP, ...(JSON.parse(request.responseText) as Partial<T4Bootstrap>) };
    }
  } catch {}
  return insideWails() ? EMPTY_BOOTSTRAP : null;
}

const boot = typeof window === "undefined" ? null : readBootstrap();

// Served by Wails itself, so it always matches the Go side and needs no npm package.
const RUNTIME_URL = "/wails/runtime.js";
const runtime: Promise<WailsRuntime> | null =
  boot === null ? null : (import(/* @vite-ignore */ RUNTIME_URL) as Promise<WailsRuntime>);
runtime?.catch((error: unknown) => console.warn("T4's native side is unavailable.", error));

/** Calls a method of T4Service. */
export async function callT4<A>(method: string, ...args: unknown[]): Promise<A> {
  if (runtime === null) throw new Error("This needs the T4 app.");
  return (await runtime).Call.ByName(`main.T4Service.${method}`, ...args) as Promise<A>;
}

/** Hears an event of the Go side. Returns the unsubscribe function. */
export function onT4Event<A>(name: string, listener: (data: A) => void): () => void {
  let stopped = false;
  let stop: (() => void) | undefined;
  void runtime
    ?.then(({ Events }) => {
      if (!stopped) stop = Events.On(name, (event) => listener(event.data as A));
    })
    .catch(() => undefined);
  return () => {
    stopped = true;
    stop?.();
  };
}

/** Whether the web client is running inside the T4 native shell. */
export const isT4 = boot !== null;

/** T4 on a phone: no terminal, no SSH, and the list and the chat take turns on the screen. */
export const isPhone = boot?.platform === "android" || boot?.platform === "ios";

export const t4PhoneOs = isPhone ? (boot?.platform === "ios" ? "iOS" : "Android") : null;
const deviceName = t4PhoneOs ?? boot?.localBootstraps.find(({ id }) => id === "primary")?.label;
export const t4DeviceLabel = deviceName ? `T4 · ${deviceName}` : "T4";

/** Whether this computer has T4's floating annotation bar. */
export const nativeAnnotateAvailable = boot?.nativeAnnotateAvailable === true;

function base64(bytes: Uint8Array): string {
  let binary = "";
  for (let start = 0; start < bytes.length; start += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
  }
  return btoa(binary);
}

/** The first connection catalog: every server paired with T4 except this computer's own. */
export function seedConnectionCatalog(servers: T4Bootstrap["savedServers"]): string | null {
  const remotes = servers.flatMap((server) => {
    if (server.isLocal || !server.token) return [];
    try {
      const url = new URL(server.baseUrl);
      const httpBaseUrl = url.toString();
      url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
      const identity = {
        environmentId: server.id,
        label: server.label,
        connectionId: `bearer:${server.id}:${new URL(httpBaseUrl).origin}`,
      };
      return [{ identity, httpBaseUrl, wsBaseUrl: url.toString(), token: server.token }];
    } catch {
      return [];
    }
  });
  if (remotes.length === 0) return null;
  return JSON.stringify({
    schemaVersion: 1,
    targets: remotes.map(({ identity }) => ({ _tag: "BearerConnectionTarget", ...identity })),
    profiles: remotes.map(({ identity, httpBaseUrl, wsBaseUrl }) => ({
      _tag: "BearerConnectionProfile",
      ...identity,
      httpBaseUrl,
      wsBaseUrl,
    })),
    credentials: remotes.map(({ identity, token }) => ({
      connectionId: identity.connectionId,
      credential: { _tag: "BearerConnectionCredential", token },
    })),
    remoteDpopTokens: [],
    disabledEnvironmentIds: [],
    pinnedEnvironmentIds: [],
  });
}

const ZOOM_STEPS = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];

export function nextZoom(current: number, direction: "in" | "out" | "reset"): number {
  if (direction === "reset") return 1;
  const next =
    direction === "in"
      ? ZOOM_STEPS.find((step) => step > current + 0.001)
      : ZOOM_STEPS.findLast((step) => step < current - 0.001);
  return next ?? current;
}

/** A CSS color of any syntax as #rrggbb. */
function hexColor(color: string): string | null {
  const context = document.createElement("canvas").getContext("2d");
  if (!context) return null;
  context.fillStyle = color;
  context.fillRect(0, 0, 1, 1);
  const [red = 0, green = 0, blue = 0, alpha] = context.getImageData(0, 0, 1, 1).data;
  if (alpha !== 255) return null;
  return `#${[red, green, blue].map((part) => part.toString(16).padStart(2, "0")).join("")}`;
}

function installPhone() {
  // Wails's runtime calls preventDefault() on contextmenu in release builds, which cancels
  // long-press text selection in Android WebView before any selection range exists.
  document.documentElement.style.setProperty("--default-contextmenu", "show");
  let painted: string | null = null;
  let timer: number | undefined;
  const paint = () => {
    const color = document.body && hexColor(getComputedStyle(document.body).backgroundColor);
    if (!color || color === painted) return;
    painted = color;
    const [red, green, blue] = [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16));
    const dark = 0.299 * red! + 0.587 * green! + 0.114 * blue! < 128;
    void callT4("SetSystemBars", color, dark).catch(() => undefined);
  };
  const paintSoon = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(paint, 50);
  };
  new MutationObserver(paintSoon).observe(document.documentElement, { attributes: true });
  window.addEventListener("load", paintSoon);

  window.t4Back = () => {
    const open = Array.from(
      document.querySelectorAll<HTMLElement>(
        '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]',
      ),
    ).filter((element) => element.checkVisibility());
    const isList = (element: Element) => element.matches('[data-slot="sidebar"]');
    const isAppModal = (element: Element) => element.hasAttribute("data-app-modal");
    const onPage = /^#\/(settings|usage|workflows|issues|pull-requests)/.test(window.location.hash);
    const nestedPopupOpen = open.some((element) => !isList(element) && !isAppModal(element));
    if (!nestedPopupOpen) {
      const mobileBack = document.querySelector<HTMLElement>("[data-settings-mobile-back]");
      if (mobileBack?.checkVisibility()) {
        mobileBack.click();
        return "handled";
      }
    }
    if (open.some((element) => !isList(element)) || (open.length > 0 && onPage)) {
      const target = document.activeElement ?? document.body;
      target.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Escape",
          code: "Escape",
          bubbles: true,
          cancelable: true,
        }),
      );
      return "handled";
    }
    if (open.length > 0 || document.querySelector("[data-phone-pairing]")) return "home";
    if (onPage && window.history.length > 1) window.history.back();
    else {
      const toList = document.querySelector<HTMLElement>("[data-sidebar-control] button");
      if (!toList) return "home";
      toList.click();
    }
    return "handled";
  };
}

function installLinuxWindowControls() {
  const mount = () => {
    if (!document.body || document.querySelector("[data-t4-linux-window-controls]")) return;
    const bar = document.createElement("div");
    bar.setAttribute("data-t4-linux-window-controls", "");
    bar.setAttribute("role", "group");
    // oxlint-disable-next-line t3code/no-untranslated-copy -- pre-React native window chrome; wailsBridge stays free of runtime imports
    bar.setAttribute("aria-label", "Window controls");
    const buttons: ReadonlyArray<{
      readonly action: string;
      readonly label: string;
      readonly method: string;
      readonly svg: string;
    }> = [
      {
        action: "minimise",
        // oxlint-disable-next-line t3code/no-untranslated-copy -- pre-React native window chrome
        label: "Minimize",
        method: "WindowMinimise",
        svg: '<svg width="12" height="12" viewBox="0 0 12 12" fill="none"><path d="M2 6h8" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/></svg>',
      },
      {
        action: "maximise",
        // oxlint-disable-next-line t3code/no-untranslated-copy -- pre-React native window chrome
        label: "Maximize",
        method: "WindowToggleMaximise",
        svg: '<svg width="12" height="12" viewBox="0 0 12 12" fill="none"><rect x="2.25" y="2.25" width="7.5" height="7.5" rx="1.25" stroke="currentColor" stroke-width="1.2"/></svg>',
      },
      {
        action: "close",
        // oxlint-disable-next-line t3code/no-untranslated-copy -- pre-React native window chrome
        label: "Close",
        method: "WindowClose",
        svg: '<svg width="12" height="12" viewBox="0 0 12 12" fill="none"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/></svg>',
      },
    ];
    for (const item of buttons) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.dataset.action = item.action;
      btn.setAttribute("aria-label", item.label);
      btn.title = item.label;
      btn.innerHTML = item.svg;
      btn.addEventListener("click", () => {
        void callT4(item.method).catch(() => undefined);
      });
      bar.appendChild(btn);
    }
    document.body.appendChild(bar);
  };
  if (document.body) {
    mount();
  } else {
    document.addEventListener("DOMContentLoaded", mount, { once: true });
  }
}

function installBridge(boot: T4Bootstrap) {
  const isMac = boot.platform === "darwin";
  const isLinux = boot.platform === "linux";
  const root = document.documentElement;
  if (boot.platform) {
    root.dataset.t4Platform = boot.platform;
  }
  if (isLinux) {
    root.classList.add("wco", "t4-linux-wco");
    root.toggleAttribute("data-t4-dmabuf-disabled", boot.dmabufDisabled === true);
    installLinuxWindowControls();
  }

  // The WebView zooms the page itself, as Electron does, so menus and dialogs keep their
  // place. Only a page outside a native window falls back to CSS zoom.
  let zoom = boot.zoom;
  const showZoom = () => {
    if (window.location.protocol !== "wails:") root.style.zoom = zoom === 1 ? "" : String(zoom);
    // The window buttons do not zoom, so the room they need shrinks as the page grows.
    if (isMac) root.style.setProperty("--desktop-window-controls-inset", `${90 / zoom}px`);
  };
  const changeZoom = (direction: "in" | "out" | "reset") => {
    const next = nextZoom(zoom, direction);
    if (next === zoom) return;
    zoom = next;
    showZoom();
    void callT4("SetZoom", zoom)
      .catch(() => undefined)
      .finally(() => window.dispatchEvent(new Event("resize")));
  };
  showZoom();
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.altKey || !(isMac ? event.metaKey : event.ctrlKey)) return;
      const direction =
        event.key === "=" || event.key === "+"
          ? "in"
          : event.key === "-" || event.key === "_"
            ? "out"
            : event.key === "0"
              ? "reset"
              : null;
      if (direction === null) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      changeZoom(direction);
    },
    true,
  );

  // The page draws it, so a double click on its empty space reaches no native title bar. The
  // drag region is in index.css. Listening first keeps Wails' own handler, which ignores macOS's
  // "Fill" setting, from toggling the window back.
  const onTitleBar = ({ button, target }: MouseEvent) =>
    button === 0 &&
    target instanceof Element &&
    getComputedStyle(target).getPropertyValue("--wails-draggable").trim() === "drag";
  window.addEventListener(
    "mousedown",
    (event) => {
      // The second press would select the word under it.
      if (event.detail > 1 && onTitleBar(event)) event.preventDefault();
    },
    true,
  );
  window.addEventListener(
    "dblclick",
    (event) => {
      if (!onTitleBar(event)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      void callT4("ToggleWindowZoom").catch(() => undefined);
    },
    true,
  );

  root.setAttribute("spellcheck", "false");
  document.addEventListener(
    "focusin",
    (event) => {
      // The first element of the path is the real one, also inside a shadow root.
      const field = event.composedPath()[0];
      if (!(field instanceof HTMLElement)) return;
      if (!field.isContentEditable && !field.matches("input, textarea")) return;
      field.setAttribute("spellcheck", "false");
      field.setAttribute("autocorrect", "off");
      field.setAttribute("autocapitalize", "off");
    },
    true,
  );

  const openExternal = (url: string) => callT4<boolean>("OpenExternal", url).catch(() => false);
  const isOutside = (url: string) =>
    /^https?:/i.test(url) && new URL(url).origin !== window.location.origin;
  const saveLink = async (href: string, name: string) => {
    const bytes = new Uint8Array(await (await fetch(href)).arrayBuffer());
    await callT4("SaveDownload", name, base64(bytes));
  };
  const takeOver = (link: HTMLAnchorElement): boolean => {
    if (link.hasAttribute("download") && /^(?:blob|data):/i.test(link.href)) {
      void saveLink(link.href, link.download || "download").catch((error: unknown) =>
        console.error("Could not save the file.", error),
      );
      return true;
    }
    if (!isOutside(link.href)) return false;
    void openExternal(link.href);
    return true;
  };
  for (const type of ["click", "auxclick"] as const) {
    window.addEventListener(type, (event) => {
      if (event.defaultPrevented || event.button > 1) return;
      const link = event
        .composedPath()
        .find((target): target is HTMLAnchorElement => target instanceof HTMLAnchorElement);
      if (link?.href && takeOver(link)) event.preventDefault();
    });
  }
  // `link.click()` on a detached element reaches no listener of the page.
  const click = HTMLAnchorElement.prototype.click;
  HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement) {
    if (this.isConnected || !this.href || !takeOver(this)) click.call(this);
  };
  const openWindow = window.open.bind(window);
  window.open = (url, ...rest) => {
    if (url !== undefined && isOutside(String(url))) {
      void openExternal(String(url));
      return null;
    }
    return openWindow(url, ...rest);
  };

  const menuListeners = new Set<(action: string) => void>();
  onT4Event<string>("t4:menu-action", (action) => {
    if (action === "zoom-in") changeZoom("in");
    else if (action === "zoom-out") changeZoom("out");
    else if (action === "zoom-reset") changeZoom("reset");
    else for (const listener of menuListeners) listener(action);
  });
  let fullscreen = false;
  const fullscreenListeners = new Set<(fullscreen: boolean) => void>();
  const setFullscreen = (next: boolean) => {
    fullscreen = next;
    for (const listener of fullscreenListeners) listener(next);
  };
  onT4Event("common:WindowFullscreen", () => setFullscreen(true));
  onT4Event("common:WindowUnFullscreen", () => setFullscreen(false));
  const subscribeTo = <A>(listeners: Set<A>, listener: A) => {
    listeners.add(listener);
    return () => void listeners.delete(listener);
  };

  const never = () => () => {};
  const unavailable = () => Promise.reject(new Error("This is not available in T4."));
  // Updates arrive with T4 itself; T3 must neither look for its own nor show an update icon.
  const updateState: DesktopUpdateState = {
    enabled: false,
    status: "disabled",
    channel: "latest",
    currentVersion: import.meta.env.APP_VERSION || "0.0.0",
    hostArch: "other",
    appArch: "other",
    runningUnderArm64Translation: false,
    availableVersion: null,
    downloadedVersion: null,
    releaseNotes: [],
    omittedReleaseCount: 0,
    downloadPercent: null,
    checkedAt: null,
    message: null,
    errorContext: null,
    canRetry: false,
  };
  const updateAction = async () => ({ accepted: false, completed: false, state: updateState });
  const wslState: DesktopWslState = {
    enabled: false,
    distro: null,
    available: false,
    wslOnly: false,
    distros: [],
    preflightError: null,
  };

  const requestSsh = async <A>(url: string, init?: RequestInit): Promise<A> => {
    const response = await fetch(url, init);
    if (!response.ok) throw new Error(`[ssh_http:${response.status}] ${await response.text()}`);
    return (await response.json()) as A;
  };
  const endpoint = (base: string, path: string) => new URL(path, base).toString();

  const local = boot.localBootstraps.find((entry) => entry.id === "primary");
  const localBootstraps = boot.localBootstraps.map(({ id, label, httpBaseUrl, wsBaseUrl }) => ({
    id,
    label,
    httpBaseUrl,
    wsBaseUrl,
  }));

  // T3 checks for these before using them, so leaving them out turns the feature off instead of
  // offering something broken: Electron's <webview> browser, pop-out windows, the t3 command,
  // controlling a local server it did not start, Apple dictation, catching sign-ins, and file drags.
  type Missing =
    | "preview"
    | "cliCommand"
    | "allowThreadPopout"
    | "setLocalEnvironmentEnabled"
    | "pickProjectFavicon"
    | "startFileDrag"
    | "appleSpeech"
    | "getServerExposureState"
    | "setServerExposureMode"
    | "setTailscaleServeEnabled"
    | "receiveProviderAuthCallback"
    | "cancelProviderAuthCallback"
    | "pickThemeFiles";
  const bridge: Omit<DesktopBridge, Missing> = {
    connectConfig: null,
    isCustomFrontend: () => false,
    getAppBranding: () => boot.branding,
    getRelayTelemetryEnabled: () => false,
    // A WebView does not tell where a dropped file came from; T3 then uploads it.
    getPathForFile: () => "",
    getClientPlatform: () => (boot.platform === "android" ? "linux" : boot.platform),
    getSystemLocale: () => boot.systemLocale || navigator.language || null,
    getPreferredSystemLanguages: () =>
      boot.preferredLanguages?.length ? boot.preferredLanguages : navigator.languages,
    getPrimaryPasteEnabled: () => true,
    getWindowFullscreenState: () => fullscreen,
    getWindowZoomFactor: () => zoom,

    getLocalEnvironmentBootstraps: () => localBootstraps,
    getLocalEnvironmentEnabled: () => local !== undefined,
    getHostEnvironmentId: async () => boot.hostEnvironmentId ?? local?.environmentId ?? null,
    // Go checks the saved credential and pairs again when the server no longer accepts it.
    getLocalEnvironmentBearerToken: () =>
      callT4<string>("LocalEnvironmentToken").catch((error: unknown) => {
        if (local?.bearerToken) return local.bearerToken;
        throw error;
      }),

    getClientSettings: async () => {
      if (boot.clientSettings === null) return null;
      decoder ??= settingsDecoder();
      return (await decoder)(boot.clientSettings) as ClientSettings;
    },
    setClientSettings: (settings) =>
      callT4("SetPreference", "t3:clientSettings", JSON.stringify(settings)),
    getConnectionCatalog: async () => {
      // Without the native side nothing can be stored either. An unknown catalog would leave the
      // window empty for good, so the servers of the bootstrap stand in.
      const native = await runtime?.then(
        () => true,
        () => false,
      );
      if (!native) return seedConnectionCatalog(boot.savedServers);
      const stored = await callT4<string | null>("GetPreference", "t3:connectionCatalog");
      if (stored !== null) return stored;
      const seeded = seedConnectionCatalog(boot.savedServers);
      if (seeded !== null) await callT4("SetPreference", "t3:connectionCatalog", seeded);
      return seeded;
    },
    setConnectionCatalog: async (catalog) => {
      await callT4("SetPreference", "t3:connectionCatalog", catalog);
      return true;
    },

    openExternal: (url) => openExternal(url),
    openSystemSettings: (pane) => callT4("OpenSystemSettings", pane),
    checkSystemPermission: async () => false,
    probeRemoteEditors: async () => [],
    pickFolder: async (options) =>
      (await callT4<string>("PickFolder", options?.initialPath ?? "")) || null,
    toLocalBackendPath: async () => null,
    setTheme: (theme) => callT4("SetAppearance", theme),
    revealWindow: () => callT4("RevealWindow"),
    revealThreadPopout: async () => {},
    setNotificationBadge: ({ count }) => callT4("SetBadge", count),
    readMedia: async (url) => {
      const media = await callT4<{ status: number; mimeType: string; data: string } | null>(
        "ReadMedia",
        url,
      ).catch(() => null);
      if (media === null) return null;
      return { ...media, data: Uint8Array.from(atob(media.data), (char) => char.charCodeAt(0)) };
    },
    writeClipboardPng: (png) => callT4("WriteClipboardPNG", base64(png)),
    pasteAsText: async () => {},
    // localApi.ts draws T3's own menu instead.
    showContextMenu: async () => null,

    discoverSshHosts: async () => {
      const hosts = await callT4<ReadonlyArray<{
        alias: string;
        hostName: string;
        user?: string;
        port?: number;
      }> | null>("ListSSHHosts");
      return (hosts ?? []).map((host) => ({
        alias: host.alias,
        hostname: host.hostName,
        username: host.user || null,
        port: host.port || null,
        source: "ssh-config" as const,
      }));
    },
    resolveSshHost: (alias) => callT4("ResolveSSHHost", alias),
    ensureSshEnvironment: async (target, options) => {
      const environment = await callT4<{
        httpBaseUrl: string;
        wsBaseUrl: string;
        pairingToken: string;
        remotePort: number;
      }>("EnsureSSHEnvironment", target, options?.issuePairingToken === true);
      return { target, ...environment, pairingToken: environment.pairingToken || null };
    },
    releaseSshTunnelClaim: async () => {},
    disconnectSshEnvironment: (target) => callT4("DisconnectSSHEnvironment", target),
    fetchSshEnvironmentDescriptor: (base) =>
      requestSsh(endpoint(base, "/.well-known/t3/environment")),
    bootstrapSshBearerSession: (base, credential) =>
      requestSsh(endpoint(base, "/oauth/token"), {
        method: "POST",
        body: new URLSearchParams({
          grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
          subject_token: credential,
          subject_token_type: "urn:t3:params:oauth:token-type:environment-bootstrap",
          requested_token_type: "urn:ietf:params:oauth:token-type:access_token",
          client_label: t4DeviceLabel,
          client_device_type: isPhone ? "mobile" : "desktop",
          ...(t4PhoneOs ? { client_os: t4PhoneOs } : {}),
        }),
      }),
    fetchSshSessionState: (base, bearerToken) =>
      requestSsh(endpoint(base, "/api/auth/session"), {
        headers: { authorization: `Bearer ${bearerToken}` },
      }),
    // ssh runs in batch mode, with keys or an agent, so it never asks for a password.
    onSshPasswordPrompt: never,
    onSshPasswordPromptSettled: never,
    resolveSshPasswordPrompt: async () => {},

    getUpdateState: () => callT4<DesktopUpdateState>("GetUpdateState").catch(() => updateState),
    checkForUpdate: () =>
      callT4<{ checked: boolean; state: DesktopUpdateState }>("CheckForUpdate").catch(() => ({
        checked: false,
        state: updateState,
      })),
    downloadUpdate: () =>
      callT4<{ accepted: boolean; completed: boolean; state: DesktopUpdateState }>(
        "DownloadUpdate",
      ).catch(updateAction),
    installUpdate: (expectedVersion) =>
      callT4<{ accepted: boolean; completed: boolean; state: DesktopUpdateState }>(
        "InstallUpdate",
        expectedVersion ?? "",
      ).catch(updateAction),
    setUpdateChannel: () => callT4<DesktopUpdateState>("GetUpdateState").catch(() => updateState),
    onUpdateState: (listener) => onT4Event<DesktopUpdateState>("t4:update-state", listener),

    getAdvertisedEndpoints: async () => [],
    getWslState: async () => wslState,
    setWslBackendEnabled: async () => wslState,
    setWslDistro: async () => wslState,
    setWslOnly: async () => wslState,

    requestSnapShotPermissions: async () => {},
    getSnapShotState: unavailable as () => Promise<DesktopSnapShotState>,
    setupSnapShot: async () => {},
    previewSnapShotConfig: async () => null,
    applySnapShotConfig: unavailable,
    checkSnapShotShortcut: async () => ({ available: false, message: null }),
    setSnapShotShortcutSuppressed: async () => {},
    listPendingSnapShots: async () => [],
    readSnapShot: unavailable,
    setSnapShotAnimationDestination: async () => {},
    dismissSnapShotAnimation: async () => {},
    acknowledgeSnapShot: async () => {},

    onMenuAction: (listener) => subscribeTo(menuListeners, listener),
    onWindowFullscreenStateChange: (listener) => subscribeTo(fullscreenListeners, listener),
    onWindowHiddenStateChange: never,
    onNotificationBadgeClear: never,
    onSystemResume: never,
    onTrackpadScrollBegin: never,
    onTrackpadScrollEnd: never,
    onSnapShotEvent: never,
    onQuitShortcut: never,
    webLinks: { setReady: async () => {}, onOpen: never },
    appActivation: { setReady: async () => {}, complete: async () => {}, onRequest: never },
  };
  window.desktopBridge = bridge as DesktopBridge;
}

if (boot !== null) installBridge(boot);
if (isPhone) installPhone();
