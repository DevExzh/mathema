#!/usr/bin/env python3
"""Release preconditions shared by the publish workflow and maintainers.

    scripts/check_release.py versions [--tag vX.Y.Z]
        The crate, macro crate and web app versions equal the tag, mathema
        depends on the exact mathema-fonts version, and CHANGELOG.md has a
        dated heading for the version ("## [X.Y.Z] - YYYY-MM-DD"), not
        "Unreleased". Without --tag the tag is v<version of Cargo.toml>, so a
        maintainer can run it before tagging.

    scripts/check_release.py ci [--commit SHA] [--wait MINUTES]
        A run of .github/workflows/ci.yml for exactly this commit, started by
        a push or by workflow_dispatch, completed successfully with every job
        successful. A queued or running run is waited for, up to --wait
        minutes (default 0); a failed GitHub CLI call is retried meanwhile. Needs the GitHub CLI with read access to Actions
        (GH_TOKEN, or `gh auth login`); GH_REPO selects the repository. The
        default commit is HEAD.
"""

import argparse
import datetime
import json
import os
import pathlib
import re
import subprocess
import sys
import time
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent

# A transient GitHub API error while waiting for CI is retried this often.
GH_ATTEMPTS = 4
GH_RETRY_SECONDS = float(os.environ.get("CHECK_RELEASE_RETRY_SECONDS", 20))

# Jobs of ci.yml a release depends on by name, so that renaming or dropping
# one is a deliberate change here too. Every other job must succeed as well.
REQUIRED_JOBS = (
    "test",
    "clippy",
    "build (library-only consumer)",
    "external compatibility",
    "miri (unsafe checks)",
    "fuzz smoke",
    "native renderer goldens",
    "package contents",
)


def fail(message):
    # The ::error:: prefix becomes an annotation in GitHub Actions and reads
    # as plain text elsewhere.
    sys.exit(f"::error::{message}")


def check_versions(tag):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", tag):
        fail(f"{tag!r} is not a release tag such as v0.1.0")
    version = tag[1:]

    def check(package, name):
        if package["name"] != name or package["version"] != version:
            fail(f"{name}: expected {tag}, got {package['name']} {package['version']}")

    root = tomllib.loads((ROOT / "Cargo.toml").read_text())
    check(root["package"], "mathema")
    fonts = tomllib.loads((ROOT / "crates/mathema-fonts/Cargo.toml").read_text())
    check(fonts["package"], "mathema-fonts")
    check(json.loads((ROOT / "web/package.json").read_text()), "mathema-web")
    if root["dependencies"]["mathema-fonts"]["version"] != "=" + version:
        fail("mathema must depend on the exact tagged mathema-fonts version")

    changelog = (ROOT / "CHANGELOG.md").read_text()
    headings = re.findall(rf"^## \[{re.escape(version)}\][^\n]*$", changelog, re.MULTILINE)
    if not headings:
        fail(f"CHANGELOG.md has no heading for [{version}]")
    if len(headings) > 1:
        fail(f"CHANGELOG.md has {len(headings)} headings for [{version}]: {headings}")
    line = headings[0]
    dated = re.fullmatch(rf"## \[{re.escape(version)}\] - (\d{{4}}-\d{{2}}-\d{{2}})", line)
    if dated is None:
        what = "still says Unreleased" if "unreleased" in line.lower() else "has no date"
        fail(f"CHANGELOG.md heading {line!r} {what}: write '## [{version}] - YYYY-MM-DD'")
    try:
        datetime.date.fromisoformat(dated.group(1))
    except ValueError:
        fail(f"CHANGELOG.md heading {line!r} has an invalid date")
    print(f"Versions and CHANGELOG.md heading match {tag} ({dated.group(1)})")


def gh_json(*args, attempts=1):
    """The JSON output of `gh args`, trying up to `attempts` times."""
    for attempt in range(1, attempts + 1):
        result = subprocess.run(["gh", *args], capture_output=True, text=True)
        if result.returncode == 0:
            try:
                return json.loads(result.stdout)
            except json.JSONDecodeError as error:
                problem = f"unreadable output: {error}"
        else:
            problem = result.stderr.strip()
        if attempt < attempts:
            print(f"gh {' '.join(args)} failed ({problem}); retrying", flush=True)
            time.sleep(GH_RETRY_SECONDS)
    fail(f"gh {' '.join(args)} failed: {problem}")


def check_ci(commit, wait_minutes):
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        fail(f"{commit!r} is not a full commit SHA")
    deadline = time.monotonic() + wait_minutes * 60
    while True:
        runs = gh_json(
            "run", "list", "--workflow", "ci.yml", "--commit", commit, "--limit", "100",
            "--json", "databaseId,event,status,conclusion,headSha,url,createdAt",
            attempts=GH_ATTEMPTS,
        )
        # A pull_request run tests a merge of the branch into its base, not
        # this commit's tree, so only push and workflow_dispatch runs count.
        runs = [
            run for run in runs
            if run["headSha"] == commit and run["event"] in ("push", "workflow_dispatch")
        ]
        # Newest first: a later successful run may pass the job check that an
        # earlier one fails.
        successful = sorted(
            (run for run in runs if run["status"] == "completed" and run["conclusion"] == "success"),
            key=lambda run: run["createdAt"],
            reverse=True,
        )
        problems = []
        for run in successful:
            problem = job_problem(run)
            if problem is None:
                print(f"CI passed for {commit}: {run['url']}")
                return
            problems.append(problem)
        pending = [run for run in runs if run["status"] != "completed"]
        if not pending:
            if problems:
                fail("; ".join(problems))
            seen = ", ".join(f"{run['url']} ({run['conclusion']})" for run in runs) or "none"
            fail(
                f"no successful ci.yml push or workflow_dispatch run for {commit} (runs: {seen}). "
                "Wait for CI on main, or start it on the tag with "
                "`gh workflow run ci.yml --ref <tag>`, then rerun this check."
            )
        if time.monotonic() >= deadline:
            fail(f"ci.yml is still running for {commit}: {pending[0]['url']}")
        print(f"Waiting for {pending[0]['url']} ({pending[0]['status']})", flush=True)
        time.sleep(60)


def job_problem(run):
    """Why the jobs of a successful run do not satisfy the gate, or None."""
    jobs = gh_json("run", "view", str(run["databaseId"]), "--json", "jobs", attempts=GH_ATTEMPTS)["jobs"]
    failed = [f"{job['name']} ({job['conclusion']})" for job in jobs if job["conclusion"] != "success"]
    if failed:
        return f"{run['url']} has jobs that did not succeed: {', '.join(failed)}"
    names = {job["name"] for job in jobs}
    missing = [name for name in REQUIRED_JOBS if name not in names]
    if missing:
        return f"{run['url']} lacks required jobs: {', '.join(missing)}"
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    versions = commands.add_parser("versions", help="check versions and the changelog heading")
    versions.add_argument("--tag", help="release tag (default: v<Cargo.toml version>)")
    ci = commands.add_parser("ci", help="check that ci.yml passed for a commit")
    ci.add_argument("--commit", help="full commit SHA (default: HEAD)")
    ci.add_argument("--wait", type=float, default=0, help="minutes to wait for a running run")
    args = parser.parse_args()

    if args.command == "versions":
        tag = args.tag
        if tag is None:
            tag = "v" + tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
        check_versions(tag)
    else:
        commit = args.commit or subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True
        ).stdout.strip()
        check_ci(commit, args.wait)


if __name__ == "__main__":
    os.chdir(ROOT)
    main()
