# Deploying the web app

The site in `apps/web` is static files served by Cloudflare Workers static assets, with no Worker code. The `deploy` job in the [CI workflow](../.github/workflows/ci.yml) publishes it on every push to `main`, once every other CI job has passed.

The site lives under a path, `https://rupamotion.com/image/`, with the documentation at `/image/docs/`. Both parts of the address, `ORIGIN` and `BASE`, are in `apps/web/src/lib/base.ts`. Cloudflare looks files up by their full path, so the build goes to `dist/image`, and `dist` is uploaded with Cloudflare's `_headers` and `_redirects` (from `apps/web/cloudflare`) at its root.

## Security headers

Two Content-Security-Policies keep images on the device. Each page has its own in a `<meta>` tag, with hashes Astro computes. A worker does not get the page's policy, so the built scripts, which include the worker that holds the images, are served with a stricter one from `_headers`: scripts and WebAssembly from the site's own origin, and nothing else.

The Rupamotion Studio and its accounts are on the same domain. A signed-in visitor's cookie goes to every address there, so both policies limit requests to `https://rupamotion.com/image/`, and pages may not open frames. Code on these pages can then not call `/api` or reach into `/studio` by those means. The rest of rupamotion.com uses analytics; this site must not.

A build therefore only works fully at its public address, and the Worker has no `workers.dev` address.

To check a build with these headers, adjusted to a local address:

```sh
pnpm --filter web build
pnpm --filter web preview          # http://localhost:4330/image/
```

## How the token is kept safe

This repository is public, so the deploy is built to keep the Cloudflare token away from code anyone can propose:

- **Pull requests never reach it.** The token is a secret of the `production` environment, which only `main` may use, and GitHub does not pass secrets to pull requests from forks. No workflow uses `pull_request_target` or `workflow_run`.
- **Build and deploy are separate jobs.** The `web` job installs dependencies, builds and tests the site without the token, and uploads `dist` as an artifact. The `deploy` job downloads it, installs `wrangler` before the token is in reach, and runs `wrangler deploy`. No project code or project dependency runs next to the token.
- **Wrangler and everything it needs is locked** by version and hash in `deploy/package-lock.json`, and installed with `npm ci --ignore-scripts`, so none of its packages can run a script on install. Dependabot proposes updates.
- **Actions are pinned to commit SHAs**, so a moved tag cannot change what runs. Dependabot keeps the pins current.
- **Every deploy waits for an approval**, by the required reviewer of the `production` environment.

### What the token can do

_Workers Scripts → Edit_ cannot be limited to one Worker: the token can replace **every Worker in the Cloudflare account**, including ones that serve other parts of the site. That is why the required reviewer below is part of the setup, not an option, and why the token gets no other permission. If other Workers in the account matter more than this site, give it an account of its own; the `rupamotion.com/image` routes need the Worker in the same account as the zone, so that also means a domain of its own.

## One-time setup

1. **Cloudflare account.**
   - Turn on two-factor authentication, with a security key or an authenticator app rather than SMS, and on the email account it signs in with.
   - Add two routes, `rupamotion.com/image` and `rupamotion.com/image/*`, in the dashboard (_Workers & Pages → rupamotion-image → Settings → Domains & Routes_), not in `wrangler.jsonc`, so the token needs no zone permission.

2. **Cloudflare API token.** _My Profile → API Tokens → Create Token → Custom token_, with:
   - Permissions: _Account → Workers Scripts → Edit_, and nothing else.
   - Account resources: this account only.
   - TTL: an end date, for example a year ahead. Make a new token before it ends.

   Do not use the Global API Key. Keep the token only in the GitHub secret of step 3, not in an `.env` file, notes or chat.

3. **GitHub environment.** In the repository, _Settings → Environments → New environment_, named `production`:
   - _Deployment branches and tags_: **Selected branches**, add `main`.
   - _Required reviewers_: yourself, so each deploy waits for your approval.
   - _Environment secrets_: `CLOUDFLARE_API_TOKEN`, the token from step 2. An environment secret, not a repository secret.

4. **Repository variables.** _Settings → Secrets and variables → Actions → Variables_:
   - `CLOUDFLARE_ACCOUNT_ID`: the account ID from the Cloudflare dashboard. It is not a secret. The deploy job is skipped until it is set.

   The site has no `robots.txt`, since crawlers only read the one at the root of the domain: list `https://rupamotion.com/image/sitemap-index.xml` in that file.

5. **Actions settings.** _Settings → Actions → General_:
   - _Fork pull request workflows from outside collaborators_: **Require approval for all outside collaborators**.
   - _Workflow permissions_: **Read repository contents and packages permissions**.
   - _Allow GitHub Actions to create and approve pull requests_: off.

6. **Branch ruleset.** _Settings → Rules → Rulesets → New branch ruleset_, targeting `main`:
   - _Restrict deletions_ and _Block force pushes_.
   - _Require a pull request before merging_ and _Require status checks to pass_ (the `rust`, `web` and `deny` jobs).

   Then a collaborator with write access cannot reach the token by pushing to `main`. The rule applies to you too: to keep pushing to `main` directly, add the _Repository admin_ role to the ruleset's _Bypass list_.

7. **Code security.** _Settings → Code security_: turn on _Secret scanning_ and _Push protection_, so a token committed by mistake is blocked before it is public.

8. **GitHub accounts.** Two-factor authentication on yours, and required for every member of the organization. Give write access only to people who need it.

## Keeping it safe

- **Review Dependabot pull requests** before merging them: they change the actions that run next to the token.
- **If the token may have leaked**, roll or delete it in Cloudflare at once, check the account's _Audit Log_ for changes you did not make, and deploy again.

## Deploying by hand

The script builds the site and installs the locked wrangler; the first time, log in with `deploy/node_modules/.bin/wrangler login`.

```sh
pnpm --filter web deploy:cloudflare
```
