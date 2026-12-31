#!/usr/bin/env python3
"""Frees the disk space of finished worktrees: their build output (`target/`, `web/node_modules/`), nothing else.

    clean-worktrees.py [--delete] [branch ...]

Lists what it would remove; `--delete` removes it. Finished means the worktree is on the exact commit of
a merged PR and no process is running in it. The main checkout and the worktree this runs from are never
touched. With branches, looks only at theirs. Standard library only; needs `gh`.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

BUILD_OUTPUT = ["target", "web/node_modules"]


def output(*command: str) -> str:
    return subprocess.run(command, stdout=subprocess.PIPE, check=True, text=True).stdout


def worktrees() -> list[tuple[Path, str, str]]:
    """(path, commit, branch or "") of each one but the main checkout, which git lists first."""
    found = []
    for block in output("git", "worktree", "list", "--porcelain").strip().split("\n\n")[1:]:
        fields = dict(line.partition(" ")[::2] for line in block.splitlines())
        branch = fields.get("branch", "").removeprefix("refs/heads/")
        found.append((Path(fields["worktree"]), fields.get("HEAD", ""), branch))
    return found


def busy_dirs() -> list[Path]:
    dirs = []
    for link in Path("/proc").glob("[0-9]*/cwd"):
        try:
            dirs.append(Path(os.readlink(link)))
        except OSError:  # ended, or another user's
            continue
    return dirs


def size(path: Path) -> int:
    return int(output("du", "-s", "--block-size=1", str(path)).split()[0])


def build_output(worktree: Path) -> list[Path]:
    """What's there of it: real directories that git ignores."""
    paths = [worktree / name for name in BUILD_OUTPUT]
    return [
        path for path in paths
        if path.is_dir() and not path.is_symlink()
        and subprocess.run(["git", "-C", worktree, "check-ignore", "-q", f"{path}/"], check=False).returncode == 0
    ]


def main() -> int:
    args = sys.argv[1:]
    delete = "--delete" in args
    branches = [arg for arg in args if arg != "--delete"]
    if any(branch.startswith("-") for branch in branches):
        print(__doc__, file=sys.stderr)
        return 2
    prs = json.loads(output("gh", "pr", "list", "--state", "merged", "--limit", "1000", "--json", "number,headRefName,headRefOid"))
    merged = {(pr["headRefName"], pr["headRefOid"]): pr["number"] for pr in prs}
    here = Path(output("git", "rev-parse", "--show-toplevel").strip())
    busy = busy_dirs()
    total = 0
    known = worktrees()
    for branch in branches:
        if branch not in [b for _, _, b in known]:
            print(f"skip  {branch}: no worktree is on it")
    for path, commit, branch in known:
        if branches and branch not in branches:
            continue
        found = build_output(path)
        if not found:
            continue
        name = f"{path} ({branch or 'no branch'})"
        number = merged.get((branch, commit))
        if path == here:
            print(f"skip  {name}: this one")
        elif number is None:
            print(f"skip  {name}: not on a merged PR's last commit")
        elif any(directory.is_relative_to(path) for directory in busy):
            print(f"skip  {name}: a process is running in it")
        else:
            freed = sum(size(directory) for directory in found)
            total += freed
            if delete:
                for directory in found:
                    shutil.rmtree(directory)
            print(f"{'freed' if delete else 'would free'} {freed / 2**30:.1f} GiB  {name}, #{number}")
    print(f"{'freed' if delete else 'would free'} {total / 2**30:.1f} GiB in all{'' if delete else '; --delete does it'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
