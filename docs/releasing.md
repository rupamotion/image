# Releasing

Every crate and npm package shares one version and is released together.

## Steps

1. Bump the version everywhere:

   ```sh
   cargo xtask version 0.1.0
   ```

2. Move the **Unreleased** entries in `CHANGELOG.md` under a `## 0.1.0 - YYYY-MM-DD` heading.
3. Open a pull request, wait for CI, merge.
4. Wait until CI has passed on `main` too, then tag the merge commit and push the tag:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

5. Approve the npm job, then the crates.io job, when the [release workflow](../.github/workflows/release.yml) asks.

The workflow runs in this order:

| Job     | What it does                                                                                          | May publish    |
| ------- | ----------------------------------------------------------------------------------------------------- | -------------- |
| Check   | The tag matches every version, its commit is on `main`, and CI passed for it                          | No             |
| Build   | Builds the CLI for 8 platforms and runs each one                                                      | No             |
| Pack    | Tests the npm package, packs the npm packages and the archives, builds every crate as it is published | No             |
| npm     | Publishes the packed platform packages, then `@rupamotion/image`, with provenance                     | npm            |
| Crates  | Publishes the crates                                                                                  | crates.io      |
| Release | Creates the GitHub release with the archives and `SHA256SUMS`                                         | GitHub release |

The jobs that may publish run no code from this project or its dependencies: they upload what the pack job made, and `cargo publish` runs with `--no-verify` because the pack job has already built every crate.

**If a job fails**, use _Re-run failed jobs_. Packages, crates and a release that are already there are skipped. If the code has to change, release a new version: neither npm nor crates.io accepts a version twice.

**Prereleases**, such as `v0.2.0-beta.1`, go to npm under the `next` tag, so `npm install @rupamotion/image` keeps giving the latest stable version, and are marked as a prerelease on GitHub.

## One-time setup

### GitHub

All of this is under _Settings_ of the repository, and only an administrator can do it.

1. **Private vulnerability reporting.** _Code security_ → turn on _Private vulnerability reporting_. [SECURITY.md](../SECURITY.md) sends people there; until it is on, its link does not work.
2. **The `release` environment.** _Environments → New environment_, named `release`:
   - _Required reviewers_: yourself, so that a pushed tag alone cannot publish.
   - _Deployment branches and tags_: **Selected branches and tags**, add the tag pattern `v*`.
3. **The `production` environment**, for the web app, also with a required reviewer: see [Deploying the web app](deploying.md#one-time-setup).
4. **Tag protection.** _Rules → Rulesets → New tag ruleset_, targeting `v*`: turn on _Restrict creations_, _Restrict updates_ and _Restrict deletions_, with the _Repository admin_ role in the _Bypass list_. Then only an administrator can start a release, and a released tag cannot move by accident.

GitHub creates an environment that does not exist when a job first names it, without any protection. Set up both before pushing the first tag.

### npm and crates.io

The READMEs shown on npm and crates.io link to the website, and a published README can only be changed with a new version. Before the first release, check that <https://rupamotion.com/image/> and its documentation are online ([Deploying the web app](deploying.md)).

Publishing uses **trusted publishing** (OIDC): no npm or crates.io tokens are stored in GitHub.

Trusted publishing can only be configured for a package that already exists. The first release of each package is therefore published once by hand, as described [below](#first-release). Configure it **shortly before the second release**, because npm drops a configuration that has not published anything within two days:

- **npm**: needs npm 11.15 or newer and two-factor authentication. In Git Bash or another shell, after `npm login`:

  ```sh
  for package in image image-{win32-{x64,arm64}-msvc,darwin-{x64,arm64},linux-{x64,arm64}-{gnu,musl}}; do
    npm trust github "@rupamotion/$package" --repo rupamotion/image --file release.yml --env release --allow-publish --yes
    sleep 2
  done
  ```

  When npm asks for the second factor, choose to skip it for the next five minutes. The same can be set on npmjs.com, under _Settings → Trusted publishing_ of each package.

- **crates.io**: for each of the eight published crates (`rupamotion-image`, and `rupamotion-image-` followed by `core`, `basic`, `png`, `jpeg`, `webp`, `metrics` and `cli`), open _Settings → Trusted Publishing_ and add the same repository, workflow and environment.

Platform packages are listed in `TARGETS` in `xtask/src/main.rs`.

## First release

Follow the steps above up to pushing the tag. The workflow builds, tests and packs everything, then waits for approval of the npm job. **Do not approve it yet**: it could not publish, since trusted publishing does not exist yet. Publish by hand what was packed, then let the run finish. You need `gh`, and a clean checkout of the tag for the crates.

1. **npm.** Download the packed packages and publish them, the platform packages first, since the main package depends on them. `<run-id>` is the number of the release run (`gh run list --workflow release.yml`). The files were packed on Linux, so this also works from Windows (in Git Bash).

   ```sh
   npm login
   gh run download <run-id> --name npm-packages --dir packed
   for file in packed/platforms/*.tgz packed/main/*.tgz; do
     npm publish "./$file" --access public
   done
   ```

   For a prerelease, add `--tag next`. npm can take several minutes to show a package after it accepts it, so wait before publishing anything again.

2. **Crates.** crates.io limits how many new crates an account may publish in a short time, so a first release of eight can stop partway with a "too many requests" error. Wait until the time it names, then run it again with `--exclude <crate>` for each crate that is already there.

   ```sh
   cargo login
   cargo publish --workspace --locked
   ```

3. **Finish the run**: approve the npm job, then the crates.io job. They find everything published, and the GitHub release is created. If a job was approved too early and failed, use `gh run rerun <run-id> --failed`.

4. Log out with `npm logout` and `cargo logout`, and delete the crates.io token.
