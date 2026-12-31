import { useAtom, useAtomRefresh, useAtomValue } from "@effect/atom-react";
import * as Effect from "effect/Effect";
import * as Stream from "effect/Stream";
import * as Atom from "effect/reactivity/Atom";
import { useGT } from "gt-react";
import { useEffect, useRef, useState } from "react";

import { useBroadcastModeEnabled } from "../../hooks/useBroadcastMode";
import { useCopyToClipboard } from "../../hooks/useCopyToClipboard";
import { useStableCallback } from "../../hooks/useStableCallback";
import { desktopSshHostsStateAtom } from "../../state/desktopSshHosts";
import { callT4, isT4 } from "../../wailsBridge";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { toastManager } from "../ui/toast";

interface EcoRequest {
  code: string;
  publicKey: string;
  name: string;
  address: string;
  id: string;
}

interface EcoPendingPoll {
  available: boolean;
  requests: ReadonlyArray<EcoRequest>;
}

// Both the settings row and the dialog subscribe to the same native poll.
const pendingRequests = Atom.make(
  Stream.tick(2500).pipe(
    Stream.mapEffect(() =>
      Effect.promise(async (): Promise<EcoPendingPoll> => {
        try {
          const requests = (await callT4<ReadonlyArray<EcoRequest>>("ListEcoPending")) ?? [];
          return { available: true, requests };
        } catch {
          return { available: false, requests: [] };
        }
      }),
    ),
  ),
);

const activeEcoInviteAtom = Atom.make<{ code: string; expiresAtMs: number } | null>(null).pipe(
  Atom.keepAlive,
);

export function EcoPendingRequestsBanner() {
  const broadcasting = useBroadcastModeEnabled();
  return isT4 && !broadcasting ? <EcoPendingRequestsList /> : null;
}

function EcoPendingRequestsList() {
  const gt = useGT();
  const result = useAtomValue(pendingRequests);
  if (result._tag !== "Success" || !result.value.requests.length) return null;
  return (
    <div data-broadcast-private className="space-y-2 py-2">
      <p className="text-xs text-muted-foreground">{gt`Only accept if the code matches on both devices.`}</p>
      {result.value.requests.map((request) => (
        <EcoRequestRow key={request.code} request={request} />
      ))}
    </div>
  );
}

function EcoRequestRow({ request }: { request: EcoRequest }) {
  const gt = useGT();
  const refresh = useAtomRefresh(pendingRequests);
  const refreshHosts = useAtomRefresh(desktopSshHostsStateAtom);
  const [busy, setBusy] = useState<"accept" | "deny" | null>(null);
  const decide = async (action: "accept" | "deny") => {
    setBusy(action);
    try {
      await callT4<void>(
        action === "accept" ? "ApproveEcoPending" : "DenyEcoPending",
        request.code,
      );
      if (action === "accept") {
        refreshHosts();
        toastManager.add({ type: "success", title: gt`Eco pairing approved` });
      }
      refresh();
    } catch (error) {
      toastManager.add({
        type: "error",
        title: gt`Could not respond to pairing request`,
        description: String(error),
      });
    }
    setBusy(null);
  };
  return (
    <div className="flex flex-wrap items-center gap-2 rounded-lg border p-3">
      <div className="min-w-0 flex-1 basis-32">
        <div dir="auto" className="truncate text-sm font-medium">
          {request.name || request.address}
        </div>
        {request.name ? (
          <div dir="ltr" className="truncate text-xs text-muted-foreground">
            {request.address}
          </div>
        ) : null}
      </div>
      <code dir="ltr" className="text-sm font-semibold tracking-wide">
        {request.code}
      </code>
      <div className="flex gap-2">
        <Button
          size="xs"
          variant="default"
          disabled={busy !== null}
          onClick={() => void decide("accept")}
        >
          {busy === "accept" ? gt`Accepting…` : gt`Accept`}
        </Button>
        <Button
          size="xs"
          variant="destructive-outline"
          disabled={busy !== null}
          onClick={() => void decide("deny")}
        >
          {busy === "deny" ? gt`Denying…` : gt`Deny`}
        </Button>
      </div>
    </div>
  );
}

interface EcoInvite {
  code: string;
  expiresInSeconds: number;
}

export function EcoInvitePanel({ onSwitchToQr }: { onSwitchToQr?: (() => void) | undefined }) {
  const gt = useGT();
  const poll = useAtomValue(pendingRequests);
  const ecoUnavailable = poll._tag === "Success" && !poll.value.available;
  const [storedInvite, setStoredInvite] = useAtom(activeEcoInviteAtom);
  const [busy, setBusy] = useState(false);
  const { copyToClipboard, isCopied } = useCopyToClipboard<string>();
  const invite = storedInvite;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- hide the code when the native invite expires
  useEffect(() => {
    if (!storedInvite) return;
    const remainingMs = storedInvite.expiresAtMs - Date.now();
    if (remainingMs <= 0) {
      setStoredInvite(null);
      return;
    }
    const timer = window.setTimeout(() => setStoredInvite(null), remainingMs);
    return () => window.clearTimeout(timer);
  }, [storedInvite, setStoredInvite]);
  const changeInvite = async () => {
    setBusy(true);
    try {
      if (invite) {
        await callT4<void>("CancelEcoInvite");
        setStoredInvite(null);
      } else {
        const created = await callT4<EcoInvite>("CreateEcoInvite");
        setStoredInvite({
          code: created.code,
          expiresAtMs: Date.now() + created.expiresInSeconds * 1000,
        });
      }
    } catch (error) {
      toastManager.add({
        type: "error",
        title: invite ? gt`Could not cancel Eco code` : gt`Could not create Eco code`,
        description: String(error),
      });
    }
    setBusy(false);
  };
  return (
    <div data-broadcast-private className="space-y-3">
      <EcoPendingRequestsList />
      {ecoUnavailable ? (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border/80 bg-muted/30 px-3 py-2.5 text-xs text-muted-foreground">
          <span>{gt`Eco is not running on this device. Start Eco to receive requests or create an Eco code.`}</span>
          {onSwitchToQr ? (
            <Button size="xs" variant="outline" onClick={onSwitchToQr}>
              {gt`Use QR code`}
            </Button>
          ) : null}
        </div>
      ) : null}
      <p className="text-sm text-muted-foreground">{gt`From your other T4 device, open Add environment → Pair with Eco and send a request or enter this code.`}</p>
      <div className="flex flex-col items-center gap-3 rounded-lg border p-4">
        {invite ? (
          <code dir="ltr" className="select-all text-2xl font-semibold tracking-widest">
            {invite.code}
          </code>
        ) : null}
        <p className="text-xs text-muted-foreground">{gt`Eco codes expire after 5 minutes.`}</p>
        <div className="flex gap-2">
          {invite ? (
            <Button size="sm" onClick={() => copyToClipboard(invite.code, invite.code)}>
              {isCopied ? gt`Copied` : gt`Copy code`}
            </Button>
          ) : null}
          <Button
            size="sm"
            variant={invite ? "outline" : "default"}
            disabled={busy || (ecoUnavailable && !invite)}
            onClick={() => void changeInvite()}
          >
            {invite ? gt`Cancel code` : gt`Create Eco code`}
          </Button>
        </div>
      </div>
    </div>
  );
}

interface EcoSession {
  sessionId: string;
  status: "waiting" | "paired" | "error" | "cancelled";
  code: string;
  serverName: string;
  address: string;
  alias: string;
  error: string;
}

export function EcoPairForm({
  disabled,
  onBusyChange,
  onPaired,
}: {
  disabled: boolean;
  onBusyChange?: ((busy: boolean) => void) | undefined;
  onPaired: (alias: string) => Promise<void>;
}) {
  const gt = useGT();
  const [address, setAddress] = useState("");
  const [code, setCode] = useState("");
  const [name, setName] = useState("");
  const [waiting, setWaiting] = useState<EcoSession | null>(null);
  const [operation, setOperation] = useState<"request" | "join" | "cancel" | null>(null);
  const [error, setError] = useState("");
  const active = useRef(true);
  const session = useRef<string | null>(null);
  const isBusy = operation !== null || waiting !== null;
  const reportBusy = useStableCallback((busy: boolean) => onBusyChange?.(busy));

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- synchronize form busy state so parent host rows cannot start a concurrent connection
  useEffect(() => {
    reportBusy(isBusy);
  }, [isBusy, reportBusy]);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- abandon the native request when the dialog closes or changes mode
  useEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      reportBusy(false);
      if (session.current)
        void callT4<void>("CancelEcoPair", session.current).catch(() => undefined);
    };
  }, [reportBusy]);

  const finish = useStableCallback(async (result: EcoSession) => {
    session.current = null;
    setWaiting(null);
    if (result.status === "paired") {
      await onPaired(result.alias);
    } else if (result.status === "error") {
      setError(result.error || gt`Pairing failed.`);
    }
  });

  const sessionId = waiting?.sessionId;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- follow the native approval session until it reaches a terminal state
  useEffect(() => {
    if (!sessionId) return;
    let stopped = false;
    let timer: number;
    const poll = async () => {
      try {
        const result = await callT4<EcoSession>("GetEcoPairStatus", sessionId);
        if (stopped || session.current !== sessionId) return;
        setError("");
        if (result.status !== "waiting") {
          await finish(result);
          return;
        }
        setWaiting(result);
      } catch (cause) {
        if (stopped) return;
        setError(String(cause));
      }
      timer = window.setTimeout(poll, 1000);
    };
    timer = window.setTimeout(poll, 1000);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [sessionId, finish]);

  const run = async (action: "request" | "join" | "cancel") => {
    setOperation(action);
    setError("");
    try {
      if (action === "cancel") {
        session.current = null;
        setWaiting(null);
        await callT4<void>("CancelEcoPair", sessionId);
      } else if (action === "join") {
        const host = await callT4<{ alias: string; serverKey: string; address: string }>(
          "JoinEcoInvite",
          code.trim().toUpperCase(),
          name.trim(),
        );
        if (active.current) await onPaired(host.alias);
      } else {
        const result = await callT4<EcoSession>("StartEcoPair", address.trim(), name.trim());
        if (result.status === "waiting") {
          if (active.current) {
            session.current = result.sessionId;
            setWaiting(result);
          } else {
            await callT4<void>("CancelEcoPair", result.sessionId);
          }
        } else if (active.current) {
          await finish(result);
        }
      }
    } catch (cause) {
      if (action === "cancel" && waiting && active.current) {
        session.current = waiting.sessionId;
        setWaiting(waiting);
      }
      setError(String(cause));
    }
    setOperation(null);
  };
  const locked = operation !== null || disabled;
  return (
    <div data-broadcast-private className="space-y-3 rounded-lg border p-4">
      <h3 className="text-sm font-medium">{gt`Pair a new device with Eco`}</h3>
      {waiting ? (
        <div role="status" className="flex flex-wrap items-center gap-3">
          <code dir="ltr" className="text-xl tracking-widest">
            {waiting.code}
          </code>
          <p className="flex-1 text-sm">{gt`Waiting for approval on ${{ server: waiting.serverName || waiting.address || address }}…`}</p>
          <Button
            size="sm"
            variant="outline"
            disabled={locked}
            onClick={() => void run("cancel")}
          >{gt`Cancel`}</Button>
        </div>
      ) : (
        <>
          <label className="grid gap-1.5 text-xs">
            {gt`Device name (optional)`}
            <Input
              value={name}
              disabled={locked}
              onChange={(event) => setName(event.target.value)}
            />
          </label>
          <div className="flex flex-wrap items-end gap-2">
            <label className="grid min-w-0 flex-1 basis-44 gap-1.5 text-xs">
              {gt`Eco address (IP:port)`}
              <Input
                dir="ltr"
                placeholder="192.168.1.40:8443"
                value={address}
                disabled={locked}
                spellCheck={false}
                onChange={(event) => setAddress(event.target.value)}
              />
            </label>
            <Button disabled={locked || !address.trim()} onClick={() => void run("request")}>
              {operation === "request" ? gt`Sending…` : gt`Send request`}
            </Button>
          </div>
          <div className="flex flex-wrap items-end gap-2">
            <label className="grid min-w-0 flex-1 basis-44 gap-1.5 text-xs">
              {gt`Or enter Eco code`}
              <Input
                data-broadcast-field
                dir="ltr"
                placeholder={gt`PXQK-G9GN`}
                value={code}
                disabled={locked}
                spellCheck={false}
                onChange={(event) => setCode(event.target.value)}
              />
            </label>
            <Button
              variant="outline"
              disabled={locked || !/^[a-z0-9]{4}-?[a-z0-9]{4}$/i.test(code.trim())}
              onClick={() => void run("join")}
            >
              {operation === "join" ? gt`Pairing…` : gt`Pair with code`}
            </Button>
          </div>
        </>
      )}
      {error ? (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : null}
    </div>
  );
}
