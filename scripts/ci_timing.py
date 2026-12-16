"""Measure validation work along the workflow dependency graph, excluding queue gaps."""
import argparse
from datetime import datetime
import json
import subprocess

TARGET = 15 * 60


def durations(jobs):
    """Use the longest runner at each fan-in. Parallel work is charged only once."""
    times = {}
    runners = 0
    limits = []
    nested_packages = set()
    for job in jobs:
        if job["status"] != "completed" or job["conclusion"] == "skipped" or job["name"] == "validation":
            continue
        # GitHub can set started_at while waiting for a hosted runner,
        # then cancel the job without ever assigning one.
        if job["conclusion"] == "cancelled" and not job.get("runner_id") and not job.get("steps"):
            continue
        start, end = [datetime.fromisoformat(job[key].replace("Z", "+00:00"))
                      for key in ("started_at", "completed_at")]
        seconds = int((end - start).total_seconds())
        if seconds < 0:
            raise ValueError(f"Negative job duration for {job['name']}")
        limits.append((start, end))
        runners += seconds
        name = job["name"].split(" / ")
        node = name[-1].split(" (")[0]
        if node == "desktop" and len(name) > 1:
            node = name[-2]
        elif node == "package" and len(name) > 1:
            # Older runs put packaging *after* environment setup. Preserve
            # their actual dependency graph when comparing measurements.
            node = "package-" + name[-2].removesuffix("-tests")
            nested_packages.add(node)
        times[node] = max(times.get(node, 0), seconds)

    if not limits:
        raise ValueError("No completed validation jobs")
    wall = (max(b for _, b in limits) - min(a for a, _ in limits)).total_seconds()
    dependencies = {
        "servers": ("trust",),
        "compile-linux": ("trust",),
        "compile-macos": ("trust",),
        "package-linux": ("compile-linux", "servers"),
        "package-macos": ("compile-macos", "servers"),
        "linux-tests": ("package-linux", "wayland", "ssh-peer"),
        "macos-tests": ("package-macos", "guest"),
        "reconcile": ("linux-tests", "macos-tests"),
    }

    if "package-linux" in nested_packages:
        dependencies["package-linux"] += ("wayland",)
        dependencies["linux-tests"] = ("package-linux",)

    def chain(node):
        if node not in times:
            return 0, []
        upstream, path = max((chain(parent) for parent in dependencies.get(node, ())),
                             default=(0, []))
        return upstream + times[node], [*path, node]

    active, path = max(chain(node) for node in times)
    return dict(seconds=active, path=path, jobs=times, wall=int(wall), total=runners)


def clock(seconds):
    return f"{seconds // 60}m {seconds % 60:02}s"


def summary(data):
    elapsed = data['seconds']
    delta = elapsed - TARGET
    status = f"{clock(delta)} over budget" if delta > 0 else "within budget"
    print("### Validation time")
    print(f"\n**{clock(elapsed)}** on the longest dependency path ({status}).")
    print(" → ".join(data["path"]))
    print(f"\nElapsed between first start and last finish was {clock(data['wall'])}. "
          f"Combined runner time was {clock(data['total'])}.")
    print("\nThe budget excludes scheduling gaps and the reporting job. "
          "Each matrix row shows its slowest job.")
    print("\n| Job | Run time |\n| --- | ---: |")
    for name, value in sorted(data["jobs"].items(), key=lambda item: -item[1]):
        print(f"| {name} | {clock(value)} |")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=int)
    args = parser.parse_args()
    pages = json.loads(subprocess.check_output([
        "gh", "api", "--paginate", "--slurp",
        f"repos/{{owner}}/{{repo}}/actions/runs/{args.run}/jobs?per_page=100",
    ]))
    summary(durations(job for page in pages for job in page["jobs"]))


if __name__ == "__main__":
    main()
