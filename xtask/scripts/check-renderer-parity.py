#!/usr/bin/env python3
"""Compare Winc CPU and GPU PNG snapshots and require a GPU execution marker."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
GPU_MARKER = "winc: completed GPU offscreen render"


def capture(command, output, test_filter):
    output.mkdir()
    env = dict(os.environ, WINC_FRAME_LOG="1", WINC_SNAPSHOT_DIR=str(output))
    env.pop("WINC_RENDERER", None)
    log_path = output / "run.log"
    with log_path.open("w", encoding="utf-8") as log:
        status = subprocess.run(
            [*command, test_filter, "--ignored", "--test-threads=1", "--nocapture"],
            cwd=ROOT,
            env=env,
            stdout=log,
            stderr=subprocess.STDOUT,
            check=False,
        )
    if status.returncode:
        raise RuntimeError(f"{output.name} snapshot tests failed. See {log_path}")
    images = {
        str(path.relative_to(output)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in output.rglob("*.png")
    }
    if not images:
        raise RuntimeError(f"{output.name} produced no PNGs. See {log_path}")
    return images, log_path.read_text(encoding="utf-8", errors="replace")


def compare(expected, actual, label):
    if expected == actual:
        print(f"{label}: {len(expected)} byte-identical PNGs")
        return
    changed = sorted(name for name in expected.keys() & actual.keys() if expected[name] != actual[name])
    missing = sorted(expected.keys() - actual.keys())
    extra = sorted(actual.keys() - expected.keys())
    raise RuntimeError(f"{label}: changed={changed}, missing={missing}, extra={extra}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--test-binary", type=Path, help="Prebuilt winc-app test executable")
    parser.add_argument(
        "--reference-binary", type=Path, required=True, help="Original CPU winc-app test executable"
    )
    parser.add_argument("--test-filter", default="app::snapshot::shots")
    parser.add_argument("--output", type=Path, help="New directory for snapshots and logs")
    args = parser.parse_args()

    try:
        output = args.output.resolve() if args.output else Path(tempfile.mkdtemp(prefix="winc-parity-"))
        if args.output:
            output.mkdir(parents=True)
        print(f"Snapshots and logs: {output}", flush=True)
        command = (
            [str(args.test_binary.resolve(strict=True))]
            if args.test_binary
            else ["cargo", "test", "--locked", "-p", "winc-app", "--lib"]
        )
        if not args.test_binary:
            command.append("--")
        cpu, cpu_log = capture(
            [str(args.reference_binary.resolve(strict=True))], output / "cpu", args.test_filter
        )
        gpu, gpu_log = capture(command, output / "gpu", args.test_filter)
        if GPU_MARKER in cpu_log or GPU_MARKER not in gpu_log:
            raise RuntimeError(f"GPU marker must appear only in {output / 'gpu' / 'run.log'}")
        compare(cpu, gpu, "CPU reference vs native GPU")
    except (OSError, RuntimeError) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
