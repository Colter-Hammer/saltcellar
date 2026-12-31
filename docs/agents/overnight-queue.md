# The overnight queue

How the scheduled "Overnight issue queue" thread works. Its prompt sets the time limit and when to stop; this says how. The thread only orchestrates: each issue is built in a thread of its own, one at a time.

## Start

1. Note the time: the limit counts from now.
2. `t3_thread_list` with `statuses: ["running", "queued", "starting", "preparing", "waiting"]` (the unfiltered list is about 40,000 characters). Another overnight queue in it: say so and stop.
3. `gh run list --branch main --limit 3`: the latest finished run must be green.
4. Pick the next work, as `issue-tracker.md` defines it, skipping an issue with an open PR or a running thread.

## Launch an issue

`t3_thread_launch` with:

- **Title**: `#<N> <issue title>`.
- **Model**: the issue's `Model:` line, as the builder's model and effort. The reviewer is the other of Opus and Sonnet, in its newest version.
- **Workspace**: `{"type": "worktree", "baseRef": "main", "startFromOrigin": true, "branch": "<type>/<slug>"}`.
- **Message**:

```
Work on issue <N>. Invoke the issue-flow skill and follow it through to its configured finish.

- You are <builder>, so the reviewer must be a different model: <reviewer>.
- This thread already has its own worktree on branch <branch>, cut from the latest origin/main: use it.
- <For each blocker: its PR, and what its report said the next issue should know.>
- Before you merge, check that the latest finished CI run on main is green. If it is red, report that instead of merging.
- Uncommitted work in the main checkout, and containers and volumes that were already there, are the owner's: leave them alone. Clean up what you started, except screenshots.
- Work only on this issue.

When you are completely finished (PR merged and issue closed) or blocked, send one short report to thread <this thread's id> with t3_thread_send: the outcome, PR and issue state, what the review caught, details you decided, what the next issues should know, and anything only the owner can do.
```

Then tell the owner what's running and end the turn. The report wakes this thread.

## When a report arrives

1. Confirm it on GitHub: the PR is `MERGED`, the issue is `CLOSED`, and main's latest finished CI run is green. A run still in progress doesn't hold up the next issue; check it at the next report.
2. `just clean-worktrees --delete <branch> …`, with every branch merged in this run: it frees each worktree's build output, about 5 GB, and leaves the branch and the files. It skips one whose agent is still ending its turn; the next report's run gets that one.
3. Tell the owner in a few lines: what they can do now, what the review caught, what the agent decided, and what needs them.
4. Launch the next issue, or finish.

## Finish

Run the cleanup once more. Wait for main's last CI run, so the summary can say whether it's green. Then report what merged, what's stuck, what needs the owner, and the next unblocked issue.
