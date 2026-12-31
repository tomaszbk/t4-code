import { groupEnvironmentDevices } from "@t3tools/client-runtime/connection";
import { hasCloudPublicConfig } from "~/cloud/publicConfig";
import { useAtomValue } from "@effect/atom-react";
import {
  type AccessClientRow,
  type AccessEnvironment,
  accessPlaceLabel,
  buildAccessClientRows,
  deviceRevocation,
  sessionRevocationCopy,
} from "@t3tools/client-runtime/access-matrix";
import {
  connectedPairingEndpoints,
  isClientSessionLive,
  isConnectClientSession,
  pairingScopePreset,
  resolveDirectPairingUrl,
  selectPairingEndpoint,
} from "@t3tools/client-runtime/environment-access";
import { AuthAccessWriteScope } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { AdvertisedEndpoint } from "@t3tools/contracts/remoteAccess";
import { buildPairingAppLink } from "@t3tools/shared/remote";
import { useGT, useMessages } from "gt-react";
import {
  BotIcon,
  type LucideIcon,
  MonitorIcon,
  LinkIcon,
  UnlinkIcon,
  SmartphoneIcon,
  TabletIcon,
  Trash2Icon,
} from "lucide-react";
import { useState } from "react";

import { useBroadcastModeEnabled } from "../../hooks/useBroadcastMode";
import { useCopyToClipboard } from "../../hooks/useCopyToClipboard";
import { useNowMinute } from "../../hooks/useNowMinute";
import { useClientSettings } from "../../hooks/useSettings";
import { authEnvironment } from "../../state/auth";
import {
  type EnvironmentPresentation,
  useEnvironment,
  useEnvironments,
  useRelayEnvironmentDiscovery,
} from "../../state/environments";
import { readEnvironmentScope, usePreparedConnection } from "../../state/session";
import { useAtomCommand } from "../../state/use-atom-command";
import { textDirection } from "../../textDirection";
import { EnvironmentMachineIcon } from "../EnvironmentMachineIcon";
import { CloudEnvironmentConnectRows } from "../cloud/CloudEnvironmentConnectList";
import { isPhone, isT4 } from "../../wailsBridge";
import { EcoHostRow, EcoInvitePanel } from "./EcoPairingControls";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { Button } from "../ui/button";
import {
  Dialog,
  DialogDescription,
  DialogHeader,
  DialogPanel,
  DialogPopup,
  DialogTitle,
} from "../ui/dialog";
import { Menu, MenuItem, MenuPopup, MenuTrigger } from "../ui/menu";
import { QRCodeSvg } from "../ui/qr-code";
import {
  AccessRevokeDialog,
  deviceRevokeRun,
  offerApproval,
  type RevokeStep,
  sessionRevokeRun,
} from "./AccessRevokeDialog";
import { formatAccessTimestamp } from "./ConnectionsSettings.logic";
import { CloudRemoteEnvironmentRows } from "./SavedEnvironmentRows";
import { accessEnvironmentsAtom } from "./accessEnvironments";
import { EnvironmentRow } from "./EnvironmentRow";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { desktopSshHostsStateAtom } from "~/state/desktopSshHosts";
import { useEnvironmentQuery } from "~/state/query";
import { settingsScopeEnvironmentLabel } from "./settingsScopeAxis";

const DEVICE_ICONS: Record<AccessClientRow["deviceType"], LucideIcon> = {
  desktop: MonitorIcon,
  mobile: SmartphoneIcon,
  tablet: TabletIcon,
  bot: BotIcon,
  unknown: MonitorIcon,
};

function usePairingEnvironments(environmentId: EnvironmentId | null) {
  const { environments: known } = useEnvironments();
  const reported = useAtomValue(accessEnvironmentsAtom);
  return reported
    .filter((entry) => environmentId === null || entry.environmentId === environmentId)
    .map((entry) => {
      const presentation = known.find((item) => item.environmentId === entry.environmentId);
      return presentation === undefined
        ? entry
        : { ...entry, label: settingsScopeEnvironmentLabel(presentation, known) };
    });
}

interface PairingEndpoints {
  readonly primaryEnvironmentId: EnvironmentId | null;
  readonly endpoints: ReadonlyArray<AdvertisedEndpoint>;
  readonly defaultEndpointKey: string | null;
}

export function PairDeviceAction(
  props: PairingEndpoints & { readonly environmentId: EnvironmentId | null },
) {
  const gt = useGT();
  const create = useAtomCommand(authEnvironment.createPairingCredential);
  const environments = usePairingEnvironments(props.environmentId);
  const writable = environments.filter(
    ({ online, canCreateLink, scopes }) =>
      online && canCreateLink && pairingScopePreset("standard", scopes ?? []).length > 0,
  );
  const [mode, setMode] = useState<"eco" | "qr" | null>(null);
  const [pairing, setPairing] = useState<{
    environmentId: EnvironmentId;
    credential: string | null;
  } | null>(null);
  const broadcasting = useBroadcastModeEnabled();
  const pair = async ({ environmentId, scopes }: AccessEnvironment) => {
    const standard = pairingScopePreset("standard", scopes ?? []);
    if (
      !readEnvironmentScope(environmentId, AuthAccessWriteScope) ||
      !standard.every((scope) => readEnvironmentScope(environmentId, scope))
    )
      return;
    const pending = { environmentId, credential: null };
    setPairing(pending);
    const result = await create({ environmentId, input: { scopes: standard } });
    // Closing and reopening the dialog must not reveal a previous request's code.
    setPairing((current) =>
      current !== pending
        ? current
        : result._tag === "Success"
          ? { environmentId, credential: result.value.credential }
          : null,
    );
  };
  const first = writable[0];
  const label =
    isT4 &&
    !isPhone &&
    props.primaryEnvironmentId &&
    props.environmentId === props.primaryEnvironmentId
      ? gt`Pair this computer`
      : gt`Pair device`;
  const close = () => {
    setMode(null);
    setPairing(null);
  };
  const showQr = () => {
    setMode("qr");
    if (!pairing && first && writable.length === 1) void pair(first);
  };
  return (
    <>
      <Button
        variant="outline"
        size="xs"
        disabled={(!isT4 && !first) || broadcasting}
        onClick={() => (isT4 ? setMode("eco") : showQr())}
      >
        <LinkIcon aria-hidden />
        <span className="sm:hidden">{gt`Pair device`}</span>
        <span className="hidden sm:inline">{label}</span>
      </Button>
      <Dialog
        open={mode !== null && !broadcasting}
        onOpenChange={(open) => {
          if (!open) close();
        }}
      >
        <DialogPopup>
          <DialogHeader>
            <DialogTitle>{label}</DialogTitle>
            {isT4 ? (
              <ToggleGroup
                aria-label={gt`Pairing method`}
                value={[mode ?? "eco"]}
                onValueChange={([value]) => {
                  if (value === "eco") setMode("eco");
                  if (value === "qr") showQr();
                }}
              >
                <Toggle value="eco">{gt`Eco`}</Toggle>
                <Toggle value="qr">{gt`QR code`}</Toggle>
              </ToggleGroup>
            ) : null}
            {mode === "qr" ? (
              <DialogDescription>{gt`Open T4 on the other device and scan the QR code or paste the pairing code.`}</DialogDescription>
            ) : null}
          </DialogHeader>
          <DialogPanel>
            {isT4 && mode !== null ? (
              <div hidden={mode !== "eco"}>
                <EcoInvitePanel onSwitchToQr={first ? showQr : undefined} onApproved={close} />
              </div>
            ) : null}
            {mode !== "qr" ? null : pairing?.credential ? (
              <PairingCode
                {...props}
                environmentId={pairing.environmentId}
                credential={pairing.credential}
              />
            ) : pairing ? (
              gt`Creating pairing code…`
            ) : first ? (
              <div className="grid gap-2">
                <p className="text-sm text-muted-foreground">{gt`Choose an environment to pair.`}</p>
                {writable.map((environment) => (
                  <Button
                    variant="outline"
                    key={environment.environmentId}
                    onClick={() => void pair(environment)}
                  >
                    <EnvironmentMachineIcon
                      aria-hidden
                      kind={environment.machine}
                      className="size-3.5"
                    />
                    <span dir={textDirection(environment.label)}>{environment.label}</span>
                  </Button>
                ))}
              </div>
            ) : (
              gt`No online environment is available for QR pairing.`
            )}
          </DialogPanel>
        </DialogPopup>
      </Dialog>
    </>
  );
}

function PairingCode(
  props: PairingEndpoints & { readonly environmentId: EnvironmentId; readonly credential: string },
) {
  const gt = useGT();
  const m = useMessages();
  const { environmentId, credential } = props;
  const environment = useEnvironment(environmentId);
  const prepared = usePreparedConnection(environmentId);
  const relay = useRelayEnvironmentDiscovery();
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const desktop =
    environmentId === props.primaryEnvironmentId
      ? props.endpoints.filter(
          (endpoint) => endpoint.status !== "unavailable" && endpoint.reachability !== "loopback",
        )
      : [];
  const endpoints =
    desktop.length > 0
      ? desktop
      : environment
        ? connectedPairingEndpoints(
            {
              entry: environment.entry,
              directEndpoints: environment.serverConfig?.directEndpoints,
              prepared: prepared._tag === "Some" ? prepared.value : null,
              connectHttpBaseUrl:
                relay.environments.get(environmentId)?.environment.endpoint.httpBaseUrl,
            },
            m,
          )
        : [];
  const selected =
    endpoints.find(({ id }) => id === selectedId) ??
    selectPairingEndpoint(endpoints, props.defaultEndpointKey);
  const qrValue = selected
    ? buildPairingAppLink(resolveDirectPairingUrl(selected.httpBaseUrl, credential))
    : null;
  const [copiedCode, setCopiedCode] = useState<string | null>(null);
  const { copyToClipboard, isCopied } = useCopyToClipboard<string>({ onCopy: setCopiedCode });
  return (
    <div data-broadcast-private className="flex flex-col items-center gap-4">
      {endpoints.length > 1 ? (
        <Menu>
          <MenuTrigger render={<Button variant="outline" size="sm" />}>
            {selected?.httpBaseUrl}
          </MenuTrigger>
          <MenuPopup>
            {endpoints.map((endpoint) => (
              <MenuItem key={endpoint.id} onClick={() => setSelectedId(endpoint.id)}>
                {endpoint.httpBaseUrl}
              </MenuItem>
            ))}
          </MenuPopup>
        </Menu>
      ) : null}
      {qrValue ? (
        <div className="rounded-xl bg-white p-3">
          <QRCodeSvg value={qrValue} size={216} level="M" marginSize={2} title={gt`Pair device`} />
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">{gt`Enable network access to pair by QR code. You can also enter the environment address and this code manually.`}</p>
      )}
      <div className="flex w-full min-w-0 items-center gap-2">
        <code dir="ltr" className="min-w-0 flex-1 select-all truncate text-xs">
          {credential}
        </code>
        <Button size="xs" variant="outline" onClick={() => copyToClipboard(credential, credential)}>
          {isCopied && copiedCode === credential ? gt`Copied` : gt`Copy pairing code`}
        </Button>
      </div>
    </div>
  );
}

export function useEnvironmentDevices(props: {
  readonly environmentId: EnvironmentId | null;
  readonly primaryEnvironmentId: EnvironmentId | null;
  readonly savedEnvironments: ReadonlyArray<EnvironmentPresentation>;
  readonly map: boolean;
}) {
  const gt = useGT();
  const m = useMessages();
  const timestampFormat = useClientSettings((settings) => settings.timestampFormat);
  const environments = usePairingEnvironments(props.environmentId);
  const deviceKey = useAtomValue(authEnvironment.deviceKeyAtom);
  const nowMs = Date.parse(`${useNowMinute()}:00Z`);
  const broadcasting = useBroadcastModeEnabled();
  const [step, setStep] = useState<RevokeStep | null>(null);
  const discovery = useEnvironmentQuery(isT4 ? desktopSshHostsStateAtom : null, m);
  const access = buildAccessClientRows(environments, deviceKey, nowMs, m);
  const { primaryEnvironmentId, savedEnvironments, map } = props;
  const { ecoByEnvironment, available, pairedByEnvironment, pairedByHost, companions } =
    groupEnvironmentDevices(
      isT4 ? savedEnvironments.map(({ entry }) => entry) : [],
      discovery.data ?? [],
      isT4 ? access : access.filter((row) => row.kind === "device"),
    );
  const formatDate = (iso: string) => formatAccessTimestamp(iso, timestampFormat);
  const unpair = (row: AccessClientRow | undefined, merged: boolean) => {
    if (!row) return null;
    const device = deviceRevocation(row, environments, deviceKey);
    const revocableSessionPlace =
      device === null
        ? row.places.find(
            (candidate) =>
              candidate.environment.canWrite &&
              candidate.environment.read === "ready" &&
              candidate.sessions.length > 0,
          )
        : undefined;
    const remove =
      device && device.targets.length > 0
        ? () => {
            const signsBackIn = row.places.some(
              ({ approved, sessions }) =>
                approved !== null || sessions.some(isConnectClientSession),
            );
            const kept = [...device.locked, ...device.unknown];
            const message = [
              gt`This device will be signed out of ${{ environments: device.targets.map(({ label }) => label).join(", ") }}.`,
              kept.length > 0
                ? gt`It may keep access to ${{ environments: kept.map(({ label }) => label).join(", ") }}.`
                : null,
              signsBackIn &&
              device.targets.some(({ approvalRequired }) => approvalRequired !== true)
                ? gt`Where device approval is off, it can sign back in through T3 Connect.`
                : null,
            ]
              .filter(Boolean)
              .join("\n\n");
            setStep({
              title: gt`Unpair ${{ name: row.name }}?`,
              message,
              confirm: gt`Unpair`,
              ...offerApproval(device.targets, signsBackIn, m),
              failed: false,
              run: deviceRevokeRun(device, device.targets, m),
            });
          }
        : revocableSessionPlace
          ? () => {
              setStep({
                ...sessionRevocationCopy(revocableSessionPlace, deviceKey, formatDate, m),
                ...offerApproval(
                  [revocableSessionPlace.environment],
                  isConnectClientSession(revocableSessionPlace.sessions[0]!),
                  m,
                ),
                confirm: gt`Unpair`,
                failed: false,
                run: sessionRevokeRun(revocableSessionPlace, m),
              });
            }
          : undefined;
    if (!remove) return null;
    const label = gt`Unpair ${{ name: row.name }}`;
    return (
      <SharedTooltipTrigger
        label={label}
        render={
          <Button
            variant="ghost-destructive"
            size="icon-xs"
            disabled={broadcasting}
            aria-label={label}
            onClick={remove}
          >
            {merged ? <UnlinkIcon aria-hidden /> : <Trash2Icon aria-hidden />}
          </Button>
        }
      />
    );
  };
  const empty = !isT4 && !companions.length;
  return {
    savedRowProps: (id: EnvironmentId) => ({
      ecoHost: ecoByEnvironment.get(id),
      unpairAction: unpair(pairedByEnvironment.get(id), true),
    }),
    rows: (
      <>
        {available.map((host) => (
          <EcoHostRow
            key={host.alias}
            host={host}
            unpairAction={unpair(pairedByHost.get(host.alias), true)}
          />
        ))}
        {companions.map((row) => {
          const live = row.places.some(({ sessions }) => sessions.some(isClientSessionLive));
          const latest = row.places.reduce((a, b) =>
            (a.sessions[0]?.lastConnectedAt ?? "") >= (b.sessions[0]?.lastConnectedAt ?? "")
              ? a
              : b,
          );
          return (
            <div key={row.key} data-broadcast-private>
              <EnvironmentRow
                kind="desktop"
                icon={DEVICE_ICONS[row.deviceType]}
                label={row.name}
                subtitle={live ? gt`Connected now` : accessPlaceLabel(latest, nowMs, m)}
              >
                {unpair(row, false)}
              </EnvironmentRow>
            </div>
          );
        })}
        {map ? null : empty ? (
          <CloudRemoteEnvironmentRows
            primaryEnvironmentId={primaryEnvironmentId}
            savedEnvironments={savedEnvironments}
          />
        ) : hasCloudPublicConfig() ? (
          <CloudEnvironmentConnectRows
            primaryEnvironmentId={primaryEnvironmentId}
            savedEnvironments={savedEnvironments}
          />
        ) : null}
        <AccessRevokeDialog step={step} onStep={setStep} />
      </>
    ),
  };
}
