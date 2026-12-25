#!/usr/bin/env bash
# Prepares a release for the Release workflow: bumps the crate version, commits, tags, and pushes
# both atomically to main, or, with RESUME_VERSION, finds an existing release tag to publish again.
# Writes release-sha and version to $GITHUB_OUTPUT.
# Inputs (environment): BUMP (patch | minor | major), RESUME_VERSION (optional, X.Y.Z).
# Runs on the GitHub-hosted Ubuntu runner only: it uses GNU sed and jq.
set -euo pipefail

crate_version() {
  cargo metadata --no-deps --format-version 1 --manifest-path "${1:-Cargo.toml}" |
    jq -r '.packages[] | select(.name == "skill-induction") | .version'
}

if [ -n "${RESUME_VERSION:-}" ]; then
  if ! [[ "$RESUME_VERSION" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
    echo "::error::resume_version must be X.Y.Z, received '$RESUME_VERSION'" >&2
    exit 1
  fi
  tag="v$RESUME_VERSION"
  if ! git rev-parse --verify --quiet "refs/tags/$tag^{commit}" >/dev/null; then
    echo "::error::Release tag $tag does not exist." >&2
    exit 1
  fi
  release_sha="$(git rev-list -n 1 "$tag")"
  tagged="$(git show "$release_sha:Cargo.toml" | sed -n 's/^version = "\(.*\)"$/\1/p' | head -n 1)"
  if [ "$tagged" != "$RESUME_VERSION" ]; then
    echo "::error::Release tag $tag has Cargo.toml version $tagged, expected $RESUME_VERSION." >&2
    exit 1
  fi
  echo "Resuming release for $tag at $release_sha"
  echo "release-sha=$release_sha" >>"$GITHUB_OUTPUT"
  echo "version=$RESUME_VERSION" >>"$GITHUB_OUTPUT"
  exit 0
fi

current="$(crate_version)"
IFS=. read -r major minor patch <<<"$current"
case "${BUMP:-}" in
  major) version="$((major + 1)).0.0" ;;
  minor) version="$major.$((minor + 1)).0" ;;
  patch) version="$major.$minor.$((patch + 1))" ;;
  *)
    echo "::error::bump must be patch, minor, or major, received '${BUMP:-}'" >&2
    exit 1
    ;;
esac

# Only the [package] version line: the first `version = "..."` at the start of a line.
sed -i "0,/^version = \".*\"$/s//version = \"$version\"/" Cargo.toml
cargo update -w
if [ "$(crate_version)" != "$version" ]; then
  echo "::error::Cargo.toml was not bumped to $version." >&2
  exit 1
fi

git add Cargo.toml Cargo.lock
git commit -m "chore(release): v$version"
if ! git pull --rebase origin main; then
  git rebase --abort >/dev/null 2>&1 || true
  echo "::error::Could not rebase the release commit onto current main. Re-run the release workflow from current main." >&2
  exit 1
fi
base="$(git rev-parse FETCH_HEAD)"
release_sha="$(git rev-parse HEAD)"
git tag -a "v$version" -m "v$version"
if ! git push --atomic origin HEAD:main "v$version"; then
  if git fetch origin main && [ "$(git rev-parse FETCH_HEAD)" != "$base" ]; then
    echo "::error::main moved while the release commit was being prepared. Re-run the release workflow from current main." >&2
  else
    echo "::error::The push of v$version failed. The lines above give the reason, such as a RELEASE_TOKEN that GitHub refuses. Fix it before running the workflow again." >&2
  fi
  exit 1
fi
echo "release-sha=$release_sha" >>"$GITHUB_OUTPUT"
echo "version=$version" >>"$GITHUB_OUTPUT"
