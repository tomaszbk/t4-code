/** A commit as T4's Go side reports it (internal/t3/vcs.go), for Git and Kai alike. */
export interface CommitNode {
  /** The Git hash or Kai revision that `parents` refers to. */
  readonly hash: string;
  readonly shortHash: string;
  readonly parents: ReadonlyArray<string>;
  readonly subject: string;
  readonly author: string;
  readonly dateISO: string;
  readonly refs: ReadonlyArray<string>;
  readonly isHead: boolean;
}

export interface CommitGraphRow {
  readonly commit: CommitNode;
  readonly lane: number;
  /** Lanes that end at this commit, pass beside it, and leave it toward its parents. */
  readonly incoming: ReadonlyArray<number>;
  readonly passing: ReadonlyArray<number>;
  readonly outgoing: ReadonlyArray<number>;
}

/** Gives every commit a lane. Expects children before their parents. */
export function layoutCommitGraph(commits: ReadonlyArray<CommitNode>): {
  readonly rows: ReadonlyArray<CommitGraphRow>;
  /** Pixels between lanes, one scale for all rows so their segments join. */
  readonly step: number;
} {
  // The commit each lane is heading to. A lane keeps its column until it gets there, and a free
  // column is reused without moving the others.
  const targets: (string | undefined)[] = [];
  const freeLane = () => {
    const hole = targets.indexOf(undefined);
    return hole === -1 ? targets.length : hole;
  };
  let lastLane = 1;
  const rows = commits.map((commit) => {
    const incoming: number[] = [];
    const passing: number[] = [];
    targets.forEach((target, lane) => {
      if (target === commit.hash) {
        incoming.push(lane);
        targets[lane] = undefined;
      } else if (target !== undefined) {
        passing.push(lane);
      }
    });
    const lane = incoming[0] ?? freeLane();
    const outgoing = [...new Set(commit.parents)].map((parent, index) => {
      const existing = targets.indexOf(parent);
      const next = index === 0 ? lane : existing === -1 ? freeLane() : existing;
      targets[next] = parent;
      return next;
    });
    lastLane = Math.max(lastLane, lane, ...outgoing);
    return { commit, lane, incoming, passing, outgoing };
  });
  return { rows, step: Math.min(14, 96 / lastLane) };
}
