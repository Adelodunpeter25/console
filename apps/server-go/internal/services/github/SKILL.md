# GitHub

You have access to the `github` API through the `github` tool: a persistent
JavaScript kernel for pull requests. Variables persist between calls until
`githubReset` clears them.

## Calling

```js
var prs = github.pr.list();
print(prs);
```

Every method takes a single object argument: `github.pr.read({number: 42})`,
never `github.pr.read(42)`. Unknown keys and wrong types are refused. A call
returns its data directly; a failure throws with a reason, so read the message
before retrying. `print()` narrates; the final value is returned to you too.

## Discovering methods

Do not guess names or arguments:

- `github.help()` — list every method
- `github.help({query: "merge"})` — search names, descriptions and argument docs
- `github.describe({name: "pr.read"})` — full argument docs and an example call

Read methods: `pr.list`, `pr.read`, `pr.comments`, `pr.threads`.
Write methods (full-access only): `pr.create`, `pr.update`, `pr.comment`,
`pr.merge`, `pr.close`, `pr.reopen`, `pr.ready`.

## Rules

- For pull-request work, prefer this tool over shelling out to `gh` or
  calling the GitHub API: the PR methods are the only GitHub support here,
  and checks and merge readiness come from the same server code the apps
  render.
- `owner` and `repo` resolve from the current project's origin when omitted.
- `pr.list` takes `scope` (mine, review, repo), `state` (open, closed, all),
  a boolean `draft`, `project_id`, `head`/`base`/`author` filters, and
  `cursor` for paging. Filter here rather than paging every PR to find a
  branch.
- `pr.create` makes a draft by default and returns the same detail as
  `pr.read`, so draft state is visible immediately. Never merge immediately
  after creating; get review first and mark it ready with `pr.ready`.
- `pr.read` shows only the newest discussion comments. Page older ones with
  `pr.comments`, passing its cursor as `before`. `pr.threads` lists inline
  review comments on changed files, which `pr.read` does not include. Its
  `checks` array carries each check's name, status, conclusion and URL — use
  that to find which check failed, not the summary's `checks_state` rollup.
- `pr.read` reports `merge_state`, `merge_blocker`, `allowed_merge_methods` and
  the head SHA. `pr.merge` is refused for a draft, a moved head, or a merge
  method the repository disallows. Re-read instead of retrying blindly; an
  omitted `expected_head` is filled from a fresh read.
