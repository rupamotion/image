# Deploying the web app

The site in `apps/web` is static files served by Cloudflare Workers static assets, with no Worker code. The `deploy` job in the [CI workflow](../.github/workflows/ci.yml) publishes it on every push to `main`, once every other CI job has passed.

## How the token is kept safe

This repository is public, so the deploy is built to keep the Cloudflare token away from code anyone can propose:

- **Pull requests never reach it.** The token is a secret of the `production` environment, which only `main` may use, and GitHub does not pass secrets to pull requests from forks. No workflow uses `pull_request_target` or `workflow_run`.
- **Build and deploy are separate jobs.** The `web` job installs dependencies, builds and tests the site without the token, and uploads `dist` as an artifact. The `deploy` job downloads it, installs one pinned `wrangler` before the token is in reach, and runs `wrangler deploy`. No project code or project dependency runs next to the token.
- **Actions are pinned to commit SHAs**, so a moved tag cannot change what runs. Dependabot keeps the pins current.
- **The token can only deploy this Worker**, nothing else in the Cloudflare account.

## One-time setup

1. **Cloudflare API token.** In the Cloudflare dashboard, _My Profile → API Tokens → Create Token → Custom token_, with:
   - _Account → Workers Scripts → Edit_, for this account only.
   - If the Worker gets a route on a zone (for example `rupamotion.com/image*`), also _Zone → Workers Routes → Edit_ for that zone only.

   Do not use the Global API Key.

2. **GitHub environment.** In the repository, _Settings → Environments → New environment_, named `production`:
   - _Deployment branches and tags_: **Selected branches**, add `main`.
   - Optional: _Required reviewers_, so each deploy waits for your approval.
   - _Environment secrets_: `CLOUDFLARE_API_TOKEN`, the token from step 1.

3. **Repository variables.** _Settings → Secrets and variables → Actions → Variables_:
   - `CLOUDFLARE_ACCOUNT_ID`: the account ID from the Cloudflare dashboard. It is not a secret. The deploy job is skipped until it is set.
   - `SITE`: the public URL of the site, used for canonical links and the sitemap.

4. **Repository settings.** _Settings → Actions → General_:
   - _Fork pull request workflows from outside collaborators_: **Require approval for all outside collaborators**.
   - _Workflow permissions_: **Read repository contents and packages permissions**.

## Deploying by hand

With wrangler installed and logged in, and `SITE` set to the public URL:

```sh
SITE=https://example.com pnpm --filter web deploy:cloudflare
```
