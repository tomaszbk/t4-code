import { useAtomValue } from "@effect/atom-react";
import { serverEnvironment } from "../../state/server";
import { useStableCallback } from "../../hooks/useStableCallback";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { T, useGT } from "gt-react";
import { GitGraphIcon } from "lucide-react";
import { type ComponentProps, useEffect, useState } from "react";

import { useEnvironmentQuery } from "~/state/query";
import { vcsEnvironment } from "~/state/vcs";
import { callT4 } from "../../wailsBridge";
import GitActionsControl from "../GitActionsControl";
import { VsCodeSourceControlIcon } from "../Icons";
import { Collapsible, CollapsiblePanel } from "../ui/collapsible";
import { ScrollArea } from "../ui/scroll-area";
import { CommitGraph } from "./CommitGraph";
import type { VcsCommitGraphResult as CommitGraphPage } from "@t3tools/contracts/git";
import { useAtomCommand } from "../../state/use-atom-command";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { BranchCounts, RepositoryAndBranch } from "./RepositoryAndBranch";
import { ThreadDetailsControl } from "./ThreadDetailsControl";
import { THREAD_DETAILS_PANEL_ICON_CLASS } from "./threadDetailsPanelStyles";

const PAGE_SIZE = 30;

export function ThreadDetailsVersionControl({
  environmentId,
  cwd,
  showCommits,
  gitGraphOpen = true,
  ...git
}: Omit<ComponentProps<typeof GitActionsControl>, "gitCwd"> & {
  readonly environmentId: EnvironmentId;
  readonly cwd: string;
  readonly showCommits: boolean;
}) {
  const gt = useGT();
  const history = useCommitHistory(
    environmentId,
    cwd,
    git.workspaceMutationId ?? null,
    gitGraphOpen && showCommits,
  );
  const gitGraphToggleLabel = gitGraphOpen ? gt`Hide Git Graph` : gt`Show Git Graph`;
  return (
    <>
      {history.legacyKai && history.page ? (
        <span className="flex min-w-0 items-center">
          <ThreadDetailsControl part="row" className="min-w-0 flex-1" disabled>
            <VsCodeSourceControlIcon className={THREAD_DETAILS_PANEL_ICON_CLASS} aria-hidden />
            <RepositoryAndBranch
              repository={git.name}
              branch={history.page.branch}
              {...(git.onToggleGitGraph
                ? {}
                : { behind: history.page.behind, ahead: history.page.ahead })}
            />
          </ThreadDetailsControl>
          {git.onToggleGitGraph ? (
            <SharedTooltipTrigger
              label={gitGraphToggleLabel}
              render={
                <ThreadDetailsControl
                  part="row"
                  className="w-auto flex-none"
                  tone={gitGraphOpen ? "primary" : "muted"}
                  aria-pressed={gitGraphOpen}
                  aria-expanded={gitGraphOpen}
                  aria-label={gitGraphToggleLabel}
                  onClick={git.onToggleGitGraph}
                />
              }
            >
              <BranchCounts behind={history.page.behind} ahead={history.page.ahead} />
              <GitGraphIcon aria-hidden className="size-4" />
            </SharedTooltipTrigger>
          ) : null}
        </span>
      ) : (
        <GitActionsControl {...git} gitCwd={cwd} gitGraphOpen={gitGraphOpen} />
      )}
      {showCommits ? (
        <Collapsible open={gitGraphOpen && Boolean(history.page?.commits.length)}>
          <CollapsiblePanel inert={!gitGraphOpen}>
            <Commits {...history} />
          </CollapsiblePanel>
        </Collapsible>
      ) : null}
    </>
  );
}

function useCommitHistory(
  environmentId: EnvironmentId,
  cwd: string,
  workspaceMutationId: string | null,
  enabled: boolean,
) {
  const read = useStableCallback(
    useAtomCommand(vcsEnvironment.commitGraph, { reportFailure: false }),
  );
  const supported = useAtomValue(serverEnvironment.configValueAtom(environmentId), (config) =>
    config ? config.environment.capabilities.vcsCommitGraph === true : null,
  );
  const [page, setPage] = useState<CommitGraphPage | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const { data: status } = useEnvironmentQuery(
    enabled ? vcsEnvironment.status({ environmentId, input: { cwd } }) : null,
  );
  const revision = [
    status?.refName,
    status?.headSha,
    status?.aheadCount,
    status?.behindCount,
    workspaceMutationId,
  ].join("\n");
  const fetchPage = useStableCallback(async (offset: number) => {
    if (supported === null) return null;
    if (!supported)
      return callT4<CommitGraphPage>("GetVCSState", environmentId, cwd, PAGE_SIZE, offset).catch(
        () => null,
      );
    const result = await read({ environmentId, input: { cwd, limit: PAGE_SIZE, offset } });
    return result._tag === "Success" ? result.value : null;
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- Refresh history after external ref changes or a terminal commit.
  useEffect(() => {
    if (!enabled || supported === null) return;
    let current = true;
    const load = () =>
      void fetchPage(0).then((next) => {
        if (!current || !next) return;
        setPage((previous) =>
          previous?.commits[0]?.hash === next.commits[0]?.hash &&
          previous &&
          previous.branch === next.branch &&
          previous.commits.length > next.commits.length
            ? {
                ...next,
                commits: [...next.commits, ...previous.commits.slice(next.commits.length)],
                hasMore: previous.hasMore,
              }
            : next,
        );
      });
    load();
    window.addEventListener("focus", load);
    return () => {
      current = false;
      window.removeEventListener("focus", load);
    };
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- A changed ref or server capability invalidates the first page.
  }, [enabled, environmentId, cwd, revision, supported, fetchPage]);
  const loadMore = async () => {
    if (!page || loadingMore) return;
    setLoadingMore(true);
    const next = await fetchPage(page.commits.length);
    if (next)
      setPage((old) =>
        old === page ? { ...next, commits: [...page.commits, ...next.commits] } : old,
      );
    setLoadingMore(false);
  };
  return { page, loadingMore, loadMore, legacyKai: supported === false && page?.vcsKind === "kai" };
}

function Commits({ page, loadingMore, loadMore }: ReturnType<typeof useCommitHistory>) {
  if (page === null || page.commits.length === 0) return null;
  return (
    <div data-thread-details-commits>
      <h3 className="flex min-h-8 items-center px-2.5 text-2xs font-medium text-muted-foreground select-none">
        <T>Commits</T>
      </h3>
      <ScrollArea scrollFade chainVerticalScroll className="h-auto max-h-[min(14.625rem,40vh)]">
        <CommitGraph commits={page.commits} />
      </ScrollArea>
      {page.hasMore && page.commits.length <= 10000 ? (
        <ThreadDetailsControl
          variant="ghost"
          size="sm"
          tone="muted"
          className="w-full active:scale-100"
          disabled={loadingMore}
          onClick={() => void loadMore()}
        >
          {loadingMore ? <T>Loading commits…</T> : <T>Load more commits</T>}
        </ThreadDetailsControl>
      ) : null}
    </div>
  );
}
