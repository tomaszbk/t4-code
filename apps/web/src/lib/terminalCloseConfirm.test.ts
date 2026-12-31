import { beforeEach, describe, expect, it, vi } from "vite-plus/test";

const { confirmMock, settingsMock, hydrateMock } = vi.hoisted(() => {
  const confirmMock = vi.fn<(message: string, options?: unknown) => Promise<boolean>>();
  return {
    confirmMock,
    settingsMock: { confirmTerminalClose: true },
    hydrateMock: vi.fn<() => Promise<void>>(),
  };
});

vi.mock("~/hooks/useSettings", () => ({
  getClientSettings: () => settingsMock,
  ensureClientSettingsHydrated: () => hydrateMock(),
}));

vi.mock("~/confirmDialog", () => ({
  requestConfirmDialog: confirmMock,
}));

import {
  EMPTY_TERMINAL_SESSION_STATE,
  selectTerminalIdsRequiringCloseConfirmation,
  type KnownTerminalSession,
} from "@t3tools/client-runtime/state/terminal";
import { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { confirmTerminalClose, isTerminalCloseConfirmPending } from "./terminalCloseConfirm";

describe("terminal close confirmation", () => {
  beforeEach(() => {
    settingsMock.confirmTerminalClose = true;
    hydrateMock.mockReset();
    hydrateMock.mockResolvedValue(undefined);
    confirmMock.mockReset();
  });

  it("closes single and multiple terminals immediately when confirmation is disabled", async () => {
    const view = {} as Window;
    settingsMock.confirmTerminalClose = false;

    await expect(confirmTerminalClose(["Terminal 1"], view)).resolves.toBe(true);
    await expect(confirmTerminalClose(["Terminal 1", "Terminal 2"], view)).resolves.toBe(true);
    expect(confirmMock).not.toHaveBeenCalled();
    expect(isTerminalCloseConfirmPending(view)).toBe(false);

    settingsMock.confirmTerminalClose = true;
    confirmMock.mockResolvedValue(false);
    await expect(confirmTerminalClose(["Terminal 1"], view)).resolves.toBe(false);
    expect(confirmMock).toHaveBeenCalledOnce();
  });

  it("requires confirmation for unknown or running terminals, and skips only confirmed idle ones", () => {
    const mk = (
      terminalId: string,
      status: "running" | "exited",
      hasRunningSubprocess: boolean,
    ): KnownTerminalSession => ({
      target: {
        environmentId: EnvironmentId.make("env-1"),
        threadId: ThreadId.make("thread-1"),
        terminalId,
      },
      state: { ...EMPTY_TERMINAL_SESSION_STATE, status, hasRunningSubprocess },
    });
    expect(selectTerminalIdsRequiringCloseConfirmation(["t1"], null)).toEqual(["t1"]);
    expect(selectTerminalIdsRequiringCloseConfirmation(["t1"], [])).toEqual(["t1"]);
    expect(
      selectTerminalIdsRequiringCloseConfirmation(
        ["idle", "exited", "busy", "missing"],
        [mk("idle", "running", false), mk("exited", "exited", true), mk("busy", "running", true)],
      ),
    ).toEqual(["busy", "missing"]);
  });
});
