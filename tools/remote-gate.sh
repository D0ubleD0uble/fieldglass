#!/usr/bin/env bash
# Entry point for the homelab SSH gate runner. The runner checks out the commit
# under test, then runs this script from the repo root as an unprivileged user.
# The exit code is the verdict.
#
# Optional arguments are passed through to `pre-commit run`, so
# `tools/remote-gate.sh cargo-fmt` runs a single hook (used to test the script).
set -u

cd "$(dirname "$0")/.." || exit 2

echo "== environment"
rustc -V
cargo -V
pre-commit --version
node --version
python3 --version
python3 -m pip list 2>/dev/null | grep -iE '^(h5py|netCDF4|numpy|hdf5plugin) ' || echo "python packages: none listed"
cargo semver-checks --version
wasmtime --version
nproc
free -g
df -h .
echo "== end environment"

# Memory decision: the job is capped at 9 GB RAM plus 3 GB swap, and the napi
# link and the parallel rustc jobs are the heavy part. Four jobs fit.
export CARGO_BUILD_JOBS=4

# CARGO_TARGET_DIR stays at the default target/, so the runner's warm target/
# is reused between jobs. build.build-dir is not set in the repo: the desktop's
# /mnt/SSD_Games/cargo-build comes from the machine-local ~/Code/rust/.cargo/
# config.toml, which does not exist on the runner, so there is nothing to
# override here. Overriding it would also move the desktop's local runs.

# rustdoc's search index grows without bound in a reused target/doc, and one
# run spent about 48 s per rustdoc call rewriting it. Start from a clean one.
rm -rf target/doc

# SKIP is left unset. No pre-push-stage hook needs a display or Electron: the
# extension tests (`npm test` in extension/, xvfb) are not a pre-commit hook.
# The pre-push hooks are cargo, python/shell self-tests, cargo-deny, npm audit
# and semgrep.
pre-commit run --hook-stage pre-push --all-files "$@"
rc=$?

echo "remote-gate: rc=$rc"
exit "$rc"
