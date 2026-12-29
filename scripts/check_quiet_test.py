#!/usr/bin/env python3
"""scripts/check-quiet runs each recipe once, keeps apart the ones that can't share, prints whole
lines and leaves nothing running when it's stopped.

A stand-in `just` on PATH lists the recipes and records when each starts and ends, so the tests need
neither the real recipes nor `just`. Standard library only.
"""

from __future__ import annotations

import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-quiet")
CARGO = ["clippy", "test", "coverage", "sqlx-offline", "api-contract"]
WEB = ["web-typecheck", "web-lint", "web-new", "web-test", "web-coverage", "web-build"]
RECIPES = ["fmt", *CARGO, "brand-new", *WEB, "e2e"]

# Runs <recipe>.sh if the test wrote one, with its start and end in the file `events`.
JUST = """#!/bin/bash
if [ "$1" = --dump ]; then cat recipes.json; exit; fi
echo "start $1" >>events
if [ -e "$1.sh" ]; then source "./$1.sh"; else sleep 0.05; fi
status=$?
echo "end $1" >>events
exit $status
"""


class CheckQuiet(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        (self.dir / "bin").mkdir()
        just = self.dir / "bin" / "just"
        just.write_text(JUST)
        just.chmod(0o755)

    def start(self, recipes: list[str], **scripts: str) -> subprocess.Popen[bytes]:
        dump = {"recipes": {"check-fast": {"dependencies": [{"recipe": recipe} for recipe in recipes]}}}
        (self.dir / "recipes.json").write_text(json.dumps(dump))
        for recipe, script in scripts.items():
            (self.dir / f"{recipe.replace('_', '-')}.sh").write_text(script)
        process = subprocess.Popen(
            [sys.executable, SCRIPT, "check-fast"], cwd=self.dir, stdout=subprocess.PIPE,
            env={**os.environ, "PATH": f"{self.dir / 'bin'}:{os.environ['PATH']}", "CHECK_QUIET_LINES": "3"},
            preexec_fn=lambda: signal.signal(signal.SIGHUP, signal.SIG_DFL),  # ignored under nohup
        )
        self.addCleanup(self.stop, process)
        return process

    def stop(self, process: subprocess.Popen[bytes]) -> None:
        """Let it stop its recipes; killing it would leave them running."""
        if process.poll() is None:
            process.terminate()
            try:
                process.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.communicate()

    def run_all(self, recipes: list[str], **scripts: str) -> tuple[int, list[str]]:
        process = self.start(recipes, **scripts)
        out, _ = process.communicate(timeout=60)
        return process.returncode, out.decode().removesuffix("\n").split("\n")

    def events(self) -> list[str]:
        return (self.dir / "events").read_text().splitlines()

    def assert_after(self, later: str, earlier: str) -> None:
        events = self.events()
        self.assertGreater(events.index(f"start {later}"), events.index(f"end {earlier}"), f"{later}, {earlier}")

    def test_every_recipe_runs_once_with_one_line(self) -> None:
        code, out = self.run_all(RECIPES)
        self.assertEqual(code, 0)
        self.assertEqual(sorted(self.events()), sorted(f"{e} {r}" for e in ["start", "end"] for r in RECIPES))
        self.assertEqual(sorted(line.split(" (")[0] for line in out[:-1]), sorted(f"ok    {r}" for r in RECIPES))
        self.assertEqual(out[-1], f"check-quiet: all {len(RECIPES)} passed")

    def test_recipes_that_cannot_share_wait(self) -> None:
        self.run_all(RECIPES)
        for earlier, later in zip(CARGO, CARGO[1:]):
            self.assert_after(later, earlier)
        for reader in ["web-typecheck", "web-lint", "web-new", "web-build"]:
            self.assert_after("web-test", reader)
        self.assert_after("web-coverage", "web-test")
        for recipe in RECIPES[:-1]:
            self.assert_after("e2e", recipe)

    def test_the_rest_run_side_by_side(self) -> None:
        # Each waits for the other to have started, so one after the other would never finish.
        meet = "touch {0}.here; until [ -e {1}.here ]; do sleep 0.02; done"
        code, _ = self.run_all(
            ["fmt", "clippy", "web-lint", "brand-new"],
            fmt=meet.format("a", "b"), clippy=meet.format("b", "c"),
            web_lint=meet.format("c", "d"), brand_new=meet.format("d", "a"),
        )
        self.assertEqual(code, 0)

    def test_a_failure_shows_its_last_lines_unmixed(self) -> None:
        fail = "for i in 1 2 3 4 5; do printf \"10%%\\r{0} $i\\n\"; done; printf '{0} \\xff end'; false"
        names = ["fmt", "deny", "layering", "web-lint"]
        code, out = self.run_all([*names, "e2e"], **{n.replace("-", "_"): fail.format(n) for n in names})
        self.assertEqual(code, 1)
        for name in names:
            at = next(i for i, line in enumerate(out) if line.startswith(f"FAIL  {name} ("))
            self.assertTrue(out[at].endswith(f"s), full log: target/check-quiet/{name}.log"), out[at])
            self.assertEqual(out[at + 1 : at + 4], [f"      10%\r{name} 4", f"      10%\r{name} 5", f"      {name} \ufffd end"])
            log = (self.dir / f"target/check-quiet/{name}.log").read_bytes()
            self.assertEqual(log.count(b"\n"), 5)
        self.assertEqual(len(out), 4 * len(names) + 2)  # and e2e still ran
        self.assertTrue(out[-1].startswith("check-quiet: 4 failed: "))
        self.assertEqual(set(out[-1].split()[3:]), set(names))

    def test_a_failure_without_output_is_one_line(self) -> None:
        _, out = self.run_all(["fmt"], fmt="false")
        self.assertEqual(len(out), 2, out)

    def test_missing_frontend_packages_stop_it_at_once(self) -> None:
        (self.dir / "web").mkdir()
        (self.dir / "web/package.json").touch()
        code, out = self.run_all(["fmt", "web-lint"])
        self.assertEqual(code, 1)
        self.assertEqual(len(out), 1)
        self.assertIn("npm --prefix web ci", out[0])
        self.assertFalse((self.dir / "events").exists(), "a recipe ran")
        (self.dir / "web/node_modules").mkdir()
        self.assertEqual(self.run_all(["fmt", "web-lint"])[0], 0)

    def test_a_signal_stops_every_recipe_and_what_it_started(self) -> None:
        for number in [signal.SIGINT, signal.SIGTERM, signal.SIGHUP, signal.SIGQUIT]:
            with self.subTest(number.name):
                for old in [*self.dir.glob("*.pid"), *self.dir.glob("*.ready"), *self.dir.glob("cleaned")]:
                    old.unlink()
                # Only builtins once it's ready: bash drops a SIGINT that a command it is running survives.
                hang = "sleep 300 & echo $! >{0}.pid; : >{0}.ready; wait"
                process = self.start(
                    ["fmt", "clippy", "test"],
                    fmt="trap 'sleep 0.3; touch cleaned' EXIT; " + hang.format("fmt"),
                    clippy=hang.format("clippy"),
                )
                deadline = time.monotonic() + 30
                while len(list(self.dir.glob("*.ready"))) < 2:
                    self.assertLess(time.monotonic(), deadline, "the recipes didn't start")
                    time.sleep(0.02)
                process.send_signal(number)
                if number != signal.SIGINT:  # a second one of these isn't a request to kill
                    time.sleep(0.1)
                    process.send_signal(number)
                out, _ = process.communicate(timeout=30)
                self.assertEqual(process.returncode, 128 + number)
                self.assertIn(b"check-quiet: stopped, with 3 unfinished", out)
                self.assertTrue((self.dir / "cleaned").exists(), "didn't wait for a recipe's cleanup")
                for pid in self.dir.glob("*.pid"):
                    with self.assertRaises(ProcessLookupError):
                        os.kill(int(pid.read_text()), 0)
                self.assertNotIn("start test", self.events())


if __name__ == "__main__":
    unittest.main()
