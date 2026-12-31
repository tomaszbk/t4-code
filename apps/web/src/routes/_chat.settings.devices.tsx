import { createFileRoute, Navigate } from "@tanstack/react-router";

export const Route = createFileRoute("/_chat/settings/devices")({
  component: () => <Navigate to="/settings/general" replace />,
});
