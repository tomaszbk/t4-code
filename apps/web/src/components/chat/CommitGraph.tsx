import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import { useGT, useMessages } from "gt-react";

import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { type CommitNode, layoutCommitGraph } from "./commitGraphLayout";

/** Matches VS Code's Source Control graph, so the curves keep their proportions. */
const ROW_HEIGHT = 26;
const MIDDLE = ROW_HEIGHT / 2;

const LANE_COLORS = [
  "text-info",
  "text-pink-600 dark:text-pink-400",
  "text-success",
  "text-warning",
  "text-violet-600 dark:text-violet-400",
  "text-cyan-600 dark:text-cyan-400",
];

/** Draws the history with one Bézier lane per line of work. Rows show the subject only. */
export function CommitGraph({ commits }: { readonly commits: ReadonlyArray<CommitNode> }) {
  const gt = useGT();
  const messages = useMessages();
  const { rows, step } = layoutCommitGraph(commits);
  const x = (lane: number) => 9 + lane * step;
  const color = (lane: number) => LANE_COLORS[lane % LANE_COLORS.length];

  return (
    <div role="list" aria-label={gt`Commits`} data-commit-graph>
      {rows.map(({ commit, lane, incoming, passing, outgoing }) => {
        const curve = (other: number, y: number) => (
          <path
            key={`${other}-${y}`}
            className={color(other)}
            d={`M${x(lane)} ${MIDDLE} C${x(lane)} ${(MIDDLE + y) / 2} ${x(other)} ${(MIDDLE + y) / 2} ${x(other)} ${y}`}
          />
        );
        return (
          <SharedTooltipTrigger
            key={commit.hash}
            render={
              <div
                role="listitem"
                className="flex items-center gap-1.5 rounded-md ps-1.5 pe-2.5 text-xs text-foreground/80 hover:bg-black/[0.035] dark:hover:bg-white/[0.08]"
                style={{ height: ROW_HEIGHT }}
              />
            }
            side="left"
            className="max-w-72"
            label={
              <div className="flex flex-col gap-1 py-0.5 text-left leading-snug">
                <div className="flex flex-wrap items-baseline gap-x-2 text-muted-foreground">
                  <code className="text-info">{commit.shortHash}</code>
                  <span>{commit.author}</span>
                  <span>{formatRelativeTimeLabel(commit.dateISO, messages)}</span>
                </div>
                <div dir="auto" className="wrap-anywhere">
                  {commit.subject}
                </div>
                {commit.refs.length > 0 ? (
                  <div className="wrap-anywhere text-info">{commit.refs.join(" · ")}</div>
                ) : null}
              </div>
            }
          >
            <svg
              width={x(Math.max(lane, ...passing, ...incoming, ...outgoing)) + 9}
              height={ROW_HEIGHT}
              className="shrink-0"
              aria-hidden
            >
              <g fill="none" stroke="currentColor" strokeWidth={Math.min(2, step / 2)}>
                {passing.map((other) => (
                  <path key={other} className={color(other)} d={`M${x(other)} 0V${ROW_HEIGHT}`} />
                ))}
                {incoming.map((other) => curve(other, 0))}
                {outgoing.map((other) => curve(other, ROW_HEIGHT))}
              </g>
              <g className={color(lane)}>
                {commit.isHead ? (
                  <circle
                    cx={x(lane)}
                    cy={MIDDLE}
                    r="6"
                    fill="var(--popover)"
                    stroke="currentColor"
                    strokeWidth="1.5"
                  />
                ) : null}
                <circle
                  cx={x(lane)}
                  cy={MIDDLE}
                  r={Math.min(3.5, step * 0.42)}
                  fill="currentColor"
                />
              </g>
            </svg>
            <span dir="auto" className="min-w-0 truncate">
              {commit.subject}
            </span>
          </SharedTooltipTrigger>
        );
      })}
    </div>
  );
}
