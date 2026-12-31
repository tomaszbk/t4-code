import { makeConsent } from "@t3tools/shared/relayTracing";
import type { TelemetryTier } from "@t3tools/contracts/settings";
export interface CloudPublicConfig {
  readonly clerkPublishableKey: string | null;
  readonly clerkJwtTemplate: string | null;
  readonly relayUrl: string | null;
  readonly relayTracing: {
    readonly tracesUrl: string | null;
    readonly tracesDataset: string | null;
    readonly tracesToken: string | null;
  };
}

export function trimNonEmpty(value: string | undefined): string | null {
  return value?.trim() || null;
}

export function resolveCloudPublicConfig(): CloudPublicConfig {
  return {
    clerkPublishableKey: null,
    clerkJwtTemplate: null,
    relayUrl: null,
    relayTracing: { tracesUrl: null, tracesDataset: null, tracesToken: null },
  };
}
export function hasCloudPublicConfig(_config?: CloudPublicConfig) {
  return false;
}
export const relayTracingConsent = makeConsent(() => false);
export function relayTelemetryEnabled() {
  return false;
}
export function resolveRelayTracingConfig() {
  return null;
}
export function setServerRelayTelemetry(_allowed: boolean | null) {}
export function setClientTelemetryTier(_tier: TelemetryTier | null) {}
export function getClientTelemetryTier(): TelemetryTier {
  return "off";
}
export function setClientLabsReader(_read: () => ReadonlyArray<string>) {}
export function getClientLabs(): ReadonlyArray<string> {
  return [];
}
