import { cn } from "~/lib/utils";
import { MiddleTruncate } from "../ui/middle-truncate";
import { THREAD_DETAILS_PANEL_LABEL_CLASS } from "./threadDetailsPanelStyles";

/** The `repo | branch` label of a checkout, and how far it is from its upstream: `↓2 ↑1`. */
export function RepositoryAndBranch(props: {
  readonly repository: string;
  readonly branch: string;
  readonly behind?: number | undefined;
  readonly ahead?: number | undefined;
}) {
  return (
    <span className="flex min-w-0 flex-1 items-center gap-1.5 text-left" aria-hidden>
      {props.repository ? (
        <>
          <span className={cn("max-w-1/2 shrink-0 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
            {props.repository}
          </span>
          <span className="shrink-0 font-normal text-muted-foreground/60">|</span>
        </>
      ) : null}
      <span className={cn("min-w-0 flex-1 truncate", THREAD_DETAILS_PANEL_LABEL_CLASS)}>
        <MiddleTruncate value={props.branch} variant="cap-aligned" className="w-full" />
      </span>
      <BranchCounts behind={props.behind} ahead={props.ahead} />
    </span>
  );
}

export function BranchCounts(props: {
  readonly behind?: number | undefined;
  readonly ahead?: number | undefined;
}) {
  return props.behind || props.ahead ? (
    <span className="shrink-0 text-xs font-normal text-muted-foreground tabular-nums">
      {[props.behind ? `↓${props.behind}` : "", props.ahead ? `↑${props.ahead}` : ""]
        .filter(Boolean)
        .join(" ")}
    </span>
  ) : null;
}
