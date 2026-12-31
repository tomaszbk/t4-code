import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { DesktopSshEnvironmentTarget } from "@t3tools/contracts/ipc";
import { isLocalLoopbackHost, normalizeHostname } from "@t3tools/shared/hostClassification";
import * as Option from "effect/Option";

import type { AccessClientRow } from "../accessMatrix.ts";
import type { ConnectionCatalogEntry } from "./catalog.ts";
import { connectionRoutes, routeHostname } from "./routes.ts";

type Host = DesktopSshEnvironmentTarget;

function hostKey(value: string) {
  return normalizeHostname(value.trim()).replace(/^::ffff:(?=\d+\.)/u, "");
}

// Display matches only. Removing a route and revoking a device still target their own IDs.
export function groupEnvironmentDevices(
  entries: ReadonlyArray<ConnectionCatalogEntry>,
  hosts: ReadonlyArray<Host>,
  access: ReadonlyArray<AccessClientRow>,
) {
  const hostCounts = new Map<string, number>();
  for (const { hostname } of hosts) {
    const key = hostKey(hostname);
    hostCounts.set(key, (hostCounts.get(key) ?? 0) + 1);
  }
  const saved = entries.map((entry) => {
    const names = new Set([hostKey(entry.target.label)]);
    const routes: Host[] = [];
    for (const route of connectionRoutes(entry)) {
      const profile = Option.getOrNull(route.profile);
      if (profile?._tag === "SshConnectionProfile") {
        routes.push(profile.target);
        names.add(hostKey(profile.target.alias));
      } else {
        const hostname = routeHostname(route);
        if (hostname) names.add(hostKey(hostname));
      }
    }
    return { id: entry.target.environmentId, names, routes };
  });
  const ecoByEnvironment = new Map<EnvironmentId, Host>();
  const claimed = new Set<Host>();
  const claim = (env: (typeof saved)[number], host: Host) => {
    if (!ecoByEnvironment.has(env.id)) ecoByEnvironment.set(env.id, host);
    env.names.add(hostKey(host.alias));
    claimed.add(host);
  };
  // Pass 1: exact SSH/Eco alias match on any saved route (claims alternate routes too).
  for (const host of hosts) {
    const alias = hostKey(host.alias);
    const match = saved.find((env) => env.routes.some((route) => hostKey(route.alias) === alias));
    if (match) claim(match, host);
  }
  // Pass 2: exact hostname + port match on any saved route.
  for (const host of hosts) {
    if (claimed.has(host)) continue;
    const hostname = hostKey(host.hostname);
    const match = saved.find((env) =>
      env.routes.some(
        (route) =>
          hostKey(route.hostname) === hostname &&
          (route.port === host.port || route.port === null || host.port === null),
      ),
    );
    if (match) claim(match, host);
  }
  // Pass 3: weak label / unique-hostname fallback for still-unmatched environments without a conflicting SSH port.
  for (const host of hosts) {
    if (claimed.has(host)) continue;
    const alias = hostKey(host.alias);
    const hostname = hostKey(host.hostname);
    const match = saved.find(
      (env) =>
        !ecoByEnvironment.has(env.id) &&
        !env.routes.some(
          (route) => route.port !== null && host.port !== null && route.port !== host.port,
        ) &&
        (env.names.has(alias) ||
          (!isLocalLoopbackHost(hostname) &&
            env.names.has(hostname) &&
            hostCounts.get(hostname) === 1)),
    );
    if (match) claim(match, host);
  }
  const available = hosts.filter((host) => !claimed.has(host));
  for (const { id, names, routes } of saved) {
    const host = ecoByEnvironment.get(id) ?? routes[0];
    if (host) {
      ecoByEnvironment.set(id, host);
      names.add(hostKey(host.hostname));
    }
    for (const route of routes) names.add(hostKey(route.hostname));
  }
  const computers = [
    ...saved.map(({ id, names }) => ({ id, names, alias: null })),
    ...available.map(({ alias, hostname }) => ({
      id: null,
      alias,
      names: new Set([hostKey(alias), hostKey(hostname)]),
    })),
  ];
  const pairedByEnvironment = new Map<EnvironmentId, AccessClientRow>();
  const pairedByHost = new Map<string, AccessClientRow>();
  const devices = access.flatMap((row) => {
    if (row.kind === "device") return [row];
    // T4's Eco tunnel registers bearer sessions without a device key. Each revokes separately.
    if (row.kind !== "sessions" || (row.name !== "T4" && !row.name.startsWith("T4 · "))) return [];
    return row.places.map((place) => ({
      ...row,
      key: JSON.stringify([place.environment.environmentId, place.sessions[0]!.sessionId]),
      places: [place],
    }));
  });
  const companions = devices.filter((device) => {
    if (device.deviceType === "mobile" || device.deviceType === "tablet") return true;
    const name = hostKey(device.name.replace(/^T4 · /u, ""));
    const named = computers.filter(({ names }) => names.has(name));
    const addresses = device.places
      .flatMap(({ sessions }) =>
        sessions.flatMap(({ client }) => (client.ipAddress ? [hostKey(client.ipAddress)] : [])),
      )
      .filter((address) => !isLocalLoopbackHost(address));
    const matches = named.length
      ? named
      : computers.filter(({ names }) => addresses.some((ip) => names.has(ip)));
    // Never collapse two distinct device keys or guess between machines sharing an address.
    const match = matches.length === 1 ? matches[0] : undefined;
    if (!match) return true;
    if (match.id !== null) {
      if (pairedByEnvironment.has(match.id)) return true;
      pairedByEnvironment.set(match.id, device);
    } else {
      if (pairedByHost.has(match.alias)) return true;
      pairedByHost.set(match.alias, device);
    }
    return false;
  });
  return { ecoByEnvironment, available, pairedByEnvironment, pairedByHost, companions };
}
