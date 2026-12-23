#!/usr/bin/env bash
# Build the Node LSIF emitters into the layout the release tarball ships.
#
# TypeScript, JavaScript and Python declare native_phase_b in the Phase B
# catalog, but their emitters (travsr-lsif-ts, travsr-lsif-py) were never in a
# published artifact: the tarball held one file, and neither emitter is on npm.
# resolve_lsif_emitter/resolve_lsif_py_emitter therefore fell through to the
# bare-PATH step on every install that was not a monorepo checkout, so those
# three languages produced no cross-file edges while `lang list` reported them
# active. This script produces the payload that closes that gap.
#
# Output layout, staged under $OUT_DIR and unpacked beside the binary:
#
#   travsr-lib/travsr-lsif-ts          single-file bundle
#   travsr-lib/travsr-lsif-ts-native/  TypeScript 7's native compiler, run by the above
#   travsr-lib/travsr-lsif-py          single-file bundle
#   travsr-lib/tree-sitter.wasm        tree-sitter runtime, loaded by the above
#   travsr-lib/tree-sitter-python.wasm Python grammar
#
# One part is platform specific: TypeScript 7 is a native binary the TS emitter
# drives over its API, so travsr-lsif-ts-native/ holds the build for the target
# named by TS_NATIVE_PLATFORM (`<platform>-<arch>` as node spells them, e.g.
# linux-arm64), defaulting to this machine's. Everything else is the same
# bytes on every target. The Python emitter parses through
# web-tree-sitter rather than the native tree-sitter addon, so the payload is
# the same bytes on every target: no prebuild to select, no libstdc++ or libc
# floor to clear, and it runs under a musl node as happily as a glibc one.
# (tree-sitter's own linux prebuilds need GLIBCXX_3.4.31, which Ubuntu 22.04,
# Debian 12 and RHEL 9 do not have, and it ships no musl build at all.)
#
# The native compiler is ~29 MB of the staged payload; the Python side is
# 866 KB all in.
#
# Usage: scripts/bundle-emitters.sh <out-dir>
set -euo pipefail

OUT_DIR="${1:?usage: bundle-emitters.sh <out-dir>}"

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
# build_one cds into each package, so every path handed to esbuild has to be
# absolute; release.yml passes a relative "dist".
mkdir -p "${OUT_DIR}"
OUT_DIR="$(cd "${OUT_DIR}" && pwd)"
lib_dir="${OUT_DIR}/travsr-lib"
mkdir -p "${lib_dir}"

# The emitters are external programs the indexer spawns, so each needs its own
# shebang and exec bit. Both dist/index.js files already carry the shebang;
# esbuild preserves it, which is why no --banner is passed (a second one would
# land on line 2 and is a syntax error).
build_one() {
  pkg="$1"
  out_name="$2"
  shift 2

  echo "==> ${pkg}"
  npm ci --prefix "${repo_root}/packages/${pkg}"
  npm run build --prefix "${repo_root}/packages/${pkg}"
  (
    cd "${repo_root}/packages/${pkg}"
    npx --no-install esbuild dist/index.js \
      --bundle \
      --platform=node \
      --target=node18 \
      --outfile="${lib_dir}/${out_name}" \
      --log-level=warning \
      "$@"
  )
  chmod +x "${lib_dir}/${out_name}"
}

build_one travsr-lsif-ts travsr-lsif-ts

# The native compiler with its lib.*.d.ts, from the platform package the
# typescript package names. npm installs only this machine's, so another
# target's (a cross build) is fetched by the same version.
host_platform="$(node -p 'process.platform + "-" + process.arch')"
ts_platform="${TS_NATIVE_PLATFORM:-${host_platform}}"
ts_pkg="@typescript/typescript-${ts_platform}"
ts_dir="${repo_root}/packages/travsr-lsif-ts/node_modules/${ts_pkg}"
if [ ! -d "${ts_dir}" ]; then
  ts_version="$(node -p "require('${repo_root}/packages/travsr-lsif-ts/node_modules/typescript/package.json').version")"
  fetch_dir="$(mktemp -d)"
  (cd "${fetch_dir}" && npm pack --silent "${ts_pkg}@${ts_version}" >/dev/null && tar -xzf ./*.tgz)
  ts_dir="${fetch_dir}/package"
fi
native_dir="${lib_dir}/travsr-lsif-ts-native"
rm -rf "${native_dir}"
cp -R "${ts_dir}/lib" "${native_dir}"
cp "${ts_dir}/LICENSE" "${ts_dir}/NOTICE.txt" "${native_dir}/"
build_one travsr-lsif-py travsr-lsif-py

# The Python bundle loads both .wasm files from its own directory, so they ride
# beside it. `npm run build` already placed them in dist/ for the same reason.
for wasm in tree-sitter.wasm tree-sitter-python.wasm; do
  cp "${repo_root}/packages/travsr-lsif-py/dist/${wasm}" "${lib_dir}/${wasm}"
done

# Smoke the bundles from the staging directory, which is the relocated layout a
# user gets: no node_modules to fall back through. A bundle that builds but
# cannot load is exactly the failure this script exists to prevent, and it is
# the one thing the release job's `test -f` cannot tell you. Each emitter's own
# fixture is reused rather than a new one invented here.
dump="$(mktemp)"
trap 'rm -f "${dump}"' EXIT

smoke() {
  name="$1"
  shift
  if ! node "${lib_dir}/${name}" "$@" > "${dump}" 2>&1; then
    echo "ERROR: ${name} failed to run from ${lib_dir}:" >&2
    head -5 "${dump}" >&2
    exit 1
  fi
  # Cross-file edges are the whole point of the emitter; a dump carrying only
  # the metaData and project vertices means it loaded but resolved nothing.
  if ! grep -q '"label":"referenceResult"' "${dump}"; then
    echo "ERROR: ${name} ran but emitted no reference edges" >&2
    exit 1
  fi
}
smoke travsr-lsif-py --root "${repo_root}/packages/travsr-lsif-py/fixtures/simple"
# Another target's compiler cannot run here (the aarch64 Linux leg is a cross
# build), so its TS bundle is smoked on CI's own runners instead.
if [ "${ts_platform}" = "${host_platform}" ]; then
  smoke travsr-lsif-ts --project "${repo_root}/packages/travsr-lsif-ts/fixtures/tsconfig.json"
else
  echo "==> not smoking travsr-lsif-ts: ${ts_platform} compiler on a ${host_platform} host"
fi

echo "==> staged $(du -sh "${lib_dir}" | cut -f1) in ${lib_dir}"
