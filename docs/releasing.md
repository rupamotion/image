# Releasing

Every crate and npm package shares one version and is released together.

## Steps

1. Bump the version everywhere:

   ```sh
   cargo xtask version 0.1.0
   ```

2. Move the **Unreleased** entries in `CHANGELOG.md` under a `## 0.1.0 - YYYY-MM-DD` heading.
3. Open a pull request, wait for CI, merge.
4. Tag the merge commit and push the tag:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

5. The [release workflow](../.github/workflows/release.yml) then:
   - checks the tag matches every version,
   - builds the CLI for 8 platforms,
   - publishes the platform packages and `@rupamotion/image` to npm, with provenance,
   - publishes the crates to crates.io,
   - creates a GitHub release with archives and `SHA256SUMS`.

Publishing runs in the `release` GitHub environment. Add required reviewers to it so a tag alone cannot publish.

## One-time setup

Publishing uses **trusted publishing** (OIDC): no npm or crates.io tokens are stored in GitHub.

Trusted publishing can only be configured for a package that already exists. The first release of each package is therefore published once by hand, with your own login. After that, configure it as follows:

- **npm**: for `@rupamotion/image` and each `@rupamotion/image-<platform>` package, open _Settings → Trusted publishing_ on npmjs.com and add the GitHub repository `rupamotion/image`, workflow `release.yml`, environment `release`.
- **crates.io**: for each published crate, open _Settings → Trusted Publishing_ and add the same repository, workflow and environment.

Platform packages are listed in `TARGETS` in `xtask/src/main.rs`.
