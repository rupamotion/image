# Deploying the web app

The site in `apps/web` is static files served by Cloudflare Workers static assets, with no Worker code. The `deploy` job in the [CI workflow](../.github/workflows/ci.yml) publishes it on every push to `main`, once every other CI job has passed.

## How the token is kept safe

This repository is public, so the deploy is built to keep the Cloudflare token away from code anyone can propose:

- **Pull requests never reach it.** The token is a secret of the `production` environment, which only `main` may use, and GitHub does not pass secrets to pull requests from forks. No workflow uses `pull_request_target` or `workflow_run`.
- **Build and deploy are separate jobs.** The `web` job installs dependencies, builds and tests the site without the token, and uploads `dist` as an artifact. The `deploy` job downloads it, installs one pinned `wrangler` before the token is in reach, and runs `wrangler deploy`. No project code or project dependency runs next to the token.
- **Actions are pinned to commit SHAs**, so a moved tag cannot change what runs. Dependabot keeps the pins current.
- **Every deploy waits for an approval**, by the required reviewer of the `production` environment.

### What the token can do

_Workers Scripts → Edit_ cannot be limited to one Worker: the token can replace **every Worker in the Cloudflare account**, including ones that serve other parts of the site. That is why the required reviewer below is part of the setup, not an option, and why the token gets no other permission. If other Workers in the account matter more than this site, give it an account of its own; a route such as `rupamotion.com/image*` needs the Worker in the same account as the zone, so that also means a domain of its own.

## One-time setup

1. **Cloudflare account.**
   - Turn on two-factor authentication, with a security key or an authenticator app rather than SMS, and on the email account it signs in with.
   - Add the custom domain or route in the dashboard (_Workers & Pages → rupamotion-image → Settings → Domains & Routes_), not in `wrangler.jsonc`, so the token needs no zone permission.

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
   - `SITE`: the public URL of the site, used for canonical links and the sitemap. Leave it unset until the domain is settled.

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

With wrangler installed and logged in, and `SITE` set to the public URL:

```sh
SITE=https://example.com pnpm --filter web deploy:cloudflare
```
