import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { useGT } from "gt-react";
import { type ReactNode } from "react";

import { useAccessEnvironment } from "../settings/useAccessEnvironment";
import { Dialog } from "../ui/dialog";
import { WizardHeader, WizardPanel, WizardPopup } from "../ui/wizard";
import { closeUseInAnotherApp } from "./useInAnotherAppDialogStore";

export function UseInAnotherAppDialog({ requested }: { readonly requested: EnvironmentId | null }) {
  const { environment, label } = useAccessEnvironment(requested);
  const gt = useGT();
  const title = `${gt`Use T3 Code in another app (MCP)`} · ${label ?? "T3 Code"}`;
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : closeUseInAnotherApp())}>
      <WizardPopup>
        <>
          <WizardHeader title={title} />
          <WizardPanel>
            <GateMessage
              title={
                environment === null
                  ? gt`Connect to an environment first.`
                  : gt`T3 Connect is not available in this build.`
              }
            />
          </WizardPanel>
        </>
      </WizardPopup>
    </Dialog>
  );
}

function GateMessage({
  title,
  lines = [],
  children,
}: {
  readonly title: string;
  readonly lines?: readonly string[];
  readonly children?: ReactNode;
}) {
  return (
    <section className="space-y-3">
      <h3 className="text-base font-medium">{title}</h3>
      {lines.length > 0 ? (
        <div className="space-y-1 text-sm text-muted-foreground">
          {lines.map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
      ) : null}
      {children}
    </section>
  );
}
