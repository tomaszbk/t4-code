import { createFileRoute, Navigate, useLocation } from "@tanstack/react-router";

function SettingsAccessRoute() {
  const { search, hash } = useLocation();
  return (
    <Navigate to="/settings/connections" search={search} hash={hash.replace(/^#/, "")} replace />
  );
}

export const Route = createFileRoute("/_chat/settings/access")({
  component: SettingsAccessRoute,
});
