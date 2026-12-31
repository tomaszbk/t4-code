import { useAtomValue } from "@effect/atom-react";
import { serverEnvironment } from "../../state/server";
import { useStableCallback } from "../../hooks/useStableCallback";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { T } from "gt-react";
import { type ComponentProps, useEffect, useState } from "react";

import { useEnvironmentQuery } from "~/state/query";
import { vcsEnvironment } from "~/state/vcs";
import { callT4 } from "../../wailsBridge";
import GitActionsControl from "../GitActionsControl";
import { VsCodeSourceControlIcon } from "../Icons";
import { ScrollArea } from "../ui/scroll-area";
import { CommitGraph } from "./CommitGraph";
import type { VcsCommitGraphResult as CommitGraphPage } from "@t3tools/contracts/git";
import { useAtomCommand } from "../../state/use-atom-command";
import { RepositoryAndBranch } from "./RepositoryAndBranch";
import { ThreadDetailsControl } from "./ThreadDetailsControl";
import { THREAD_DETAILS_PANEL_ICON_CLASS } from "./threadDetailsPanelStyles";

const PAGE_SIZE = 30;

export function ThreadDetailsVersionControl({
  environmentId,
  cwd,
  showCommits,
  ...git
}: Omit<ComponentProps<typeof GitActionsControl>, "gitCwd"> & {
  readonly environmentId: EnvironmentId;
  readonly cwd: string;
  readonly showCommits: boolean;
}) {
  const history = useCommitHistory(environmentId, cwd, git.workspaceMutationId ?? null);
  return (
    <>
      {history.legacyKai && history.page ? (
        <ThreadDetailsControl part="row" disabled>
          <VsCodeSourceControlIcon className={THREAD_DETAILS_PANEL_ICON_CLASS} aria-hidden />
          <RepositoryAndBranch
            repository={git.name}
            branch={history.page.branch}
            behind={history.page.behind}
            ahead={history.page.ahead}
          />
        </ThreadDetailsControl>
      ) : (
        <GitActionsControl {...git} gitCwd={cwd} />
      )}
      {showCommits ? <Commits {...history} /> : null}
    </>
  );
}

function useCommitHistory(
  environmentId: EnvironmentId,
  cwd: string,
  workspaceMutationId: string | null,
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
    vcsEnvironment.status({ environmentId, input: { cwd } }),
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
  }, [environmentId, cwd, revision, supported, fetchPage]);
  const loadMore = async () => {
    if (!page || loadingMore) return;
    setLoadingMore(true);
    try {
      const next = await fetchPage(page.commits.length);
      if (next)
        setPage((old) =>
          old === page ? { ...next, commits: [...page.commits, ...next.commits] } : old,
        );
    } finally {
      setLoadingMore(false);
    }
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
