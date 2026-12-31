import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import {
  isAtomCommandInterrupted,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import { readPairingAppLink } from "@t3tools/shared/remote";
import { T, useGT, useMessages } from "gt-react";
import { useState } from "react";

import { APP_DISPLAY_NAME } from "~/branding";
import { connectPairing as connectPairingAtom } from "~/connection/onboarding";

import { useAtomCommand } from "../state/use-atom-command";
import { CommandBlock } from "./CommandBlock";
import { parsePairingUrlFields } from "./settings/ConnectionsSettings.logic";
import { type PairingFields, ScanPairingQr } from "./settings/ScanPairingQr";
import { Button } from "./ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "./ui/empty";
import { Input } from "./ui/input";
import { SidebarInset } from "./ui/sidebar";
import { WorkspacePageHeader } from "./WorkspacePageHeader";

/** What the phone app shows until it is paired with a first computer. */
export function PhonePairing() {
  const gt = useGT();
  const m = useMessages();
  const connectPairing = useAtomCommand(connectPairingAtom, { reportFailure: false });
  const [link, setLink] = useState("");
  const [pairing, setPairing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const pair = async (fields: PairingFields) => {
    setPairing(true);
    setError(null);
    const result = await connectPairing(fields);
    // Once paired, the threads take the place of this screen.
    setPairing(false);
    if (result._tag !== "Failure" || isAtomCommandInterrupted(result)) return;
    const cause = squashAtomCommandFailure(result);
    setError(
      cause instanceof Error
        ? (thrownErrorMessage(cause, m) ?? cause.message)
        : gt`Could not connect. Check the link and try again.`,
    );
  };
  const pairLink = () => {
    const fields = parsePairingUrlFields(readPairingAppLink(link.trim()) ?? link);
    if (fields) void pair(fields);
    else setError(gt`Paste the whole link that t3 pair shows.`);
  };

  return (
    <SidebarInset data-phone-pairing="" className="h-dvh min-h-0 overflow-hidden overscroll-y-none">
      <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-x-hidden overflow-y-auto bg-background">
        <WorkspacePageHeader>
          <span className="text-sm font-medium text-foreground">{APP_DISPLAY_NAME}</span>
        </WorkspacePageHeader>
        <Empty className="flex-1">
          <EmptyHeader>
            <EmptyTitle>
              <T>No computer connected</T>
            </EmptyTitle>
            <EmptyDescription>
              <T>Your agents run on your computer.</T>
            </EmptyDescription>
          </EmptyHeader>
          <EmptyContent className="items-stretch text-left">
            <p>
              <T>Run on your computer:</T>
            </p>
            <CommandBlock command="t3 pair" />
            <ScanPairingQr
              className="mt-3 w-full"
              disabled={pairing}
              onScan={(fields) => void pair(fields)}
            />
            <form
              className="flex gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                pairLink();
              }}
            >
              <Input
                dir="ltr"
                type="url"
                inputMode="url"
                aria-label={gt`Pairing link`}
                placeholder={gt`Pairing link`}
                autoComplete="off"
                spellCheck={false}
                value={link}
                disabled={pairing}
                onChange={(event) => {
                  setLink(event.target.value);
                  setError(null);
                }}
              />
              <Button
                type="submit"
                variant="outline"
                className="h-auto shrink-0"
                disabled={pairing || link.trim() === ""}
              >
                {pairing ? gt`Connecting…` : gt`Connect`}
              </Button>
            </form>
            {error ? (
              <p className="text-xs text-destructive" role="alert">
                {error}
              </p>
            ) : null}
          </EmptyContent>
        </Empty>
      </div>
    </SidebarInset>
  );
}
