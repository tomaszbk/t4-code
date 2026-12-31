import { useAtomValue } from "@effect/atom-react";
import { connectLinkedEnvironment } from "@t3tools/client-runtime/linked-thread";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { msg, useMessages } from "gt-react";
import { useEffect } from "react";

import { connectPairing, reachesEnvironment } from "../connection/onboarding";
import { useEnvironments } from "../state/environments";
import { peerLinkEnvironment, usePeerLinkHosts } from "../state/peerLinks";
import { useEnvironmentQuery } from "../state/query";
import { useAtomCommand } from "../state/use-atom-command";
import { toastManager } from "./ui/toast";

// Tracks peers already attempted in this app session so an asleep machine is not probed repeatedly.
const attemptedPeerIds = new Set<string>();

function HostPeerAutoPair({
  viaEnvironmentId,
  knownEnvironmentIds,
}: {
  readonly viaEnvironmentId: EnvironmentId;
  readonly knownEnvironmentIds: ReadonlySet<string>;
}) {
  const m = useMessages();
  const mayPair = useAtomValue(peerLinkEnvironment.pairClient.permissionAtom(viaEnvironmentId));
  const names = useEnvironmentQuery(
    mayPair ? peerLinkEnvironment.names({ environmentId: viaEnvironmentId, input: {} }) : null,
  );
  const quiet = { reportFailure: false, reportDefect: false } as const;
  const requestPairing = useAtomCommand(peerLinkEnvironment.pairClient, quiet);
  const reaches = useAtomCommand(reachesEnvironment, quiet);
  const pair = useAtomCommand(connectPairing, quiet);

  const links = names.data?.links;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- auto-pairs unadded peer computers discovered via a connected host's peer links
  useEffect(() => {
    if (!mayPair || !links || links.length === 0) return;
    for (const peer of links) {
      if (knownEnvironmentIds.has(peer.environmentId) || attemptedPeerIds.has(peer.environmentId)) {
        continue;
      }
      attemptedPeerIds.add(peer.environmentId);
      void connectLinkedEnvironment({
        label: peer.label,
        requestPairing: async () => {
          const result = await requestPairing({
            environmentId: viaEnvironmentId,
            input: { environmentId: peer.environmentId },
          });
          return result._tag === "Success" ? result.value : null;
        },
        reaches: async (host) => {
          const result = await reaches({ host, environmentId: peer.environmentId });
          return result._tag === "Success" && result.value;
        },
        pair: async ({ host, pairingCode }) => {
          const result = await pair({
            host,
            pairingCode,
            expectedEnvironmentId: peer.environmentId,
          });
          return result._tag === "Success";
        },
      }).then((outcome) => {
        if (outcome.type === "connected") {
          toastManager.add({
            type: "info",
            title: m(msg`Connected to ${{ label: peer.label }}`),
          });
        }
      });
    }
  }, [knownEnvironmentIds, links, m, mayPair, pair, reaches, requestPairing, viaEnvironmentId]);

  return null;
}

/**
 * Automatically pairs any computers linked to an already-connected host (e.g. pairing a phone
 * with one PC automatically connects the user's other linked PCs via peerLinks.pairClient).
 */
export function AutoPairLinkedPeers() {
  const { environments } = useEnvironments();
  const hosts = usePeerLinkHosts();
  if (hosts.length === 0) return null;
  const knownEnvironmentIds = new Set<string>(
    environments.map((environment) => environment.environmentId),
  );
  return (
    <>
      {hosts.map((host) => (
        <HostPeerAutoPair
          key={host.environmentId}
          viaEnvironmentId={host.environmentId}
          knownEnvironmentIds={knownEnvironmentIds}
        />
      ))}
    </>
  );
}
