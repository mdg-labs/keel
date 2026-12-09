# Security policy

Keel is in early development and has no released version yet. Security fixes land on the
development branch and ship with the next build.

## Reporting a vulnerability

Please do not open a public issue for a vulnerability.

Report it privately through GitHub: on the repository's **Security** tab, choose **Report a
vulnerability**. Include what you found, how to reproduce it, and the version or commit you
tested.

You can expect a first answer within a week. We will tell you whether we can reproduce the
problem, what we plan to do, and when a fix is available. We credit reporters in the advisory
unless you ask us not to.

## Scope

Keel is a local-first desktop app: your data stays on your machine, and there is no Keel server
or account. Reports we are most interested in:

- a file, an imported document or an update from another replica that makes Keel run code, lose
  data or corrupt a workspace;
- a way for another local user or process to read or change a workspace it should not reach
  (through the CLI, the MCP server or any local channel);
- a dependency of the shipped app with a known vulnerability that Keel actually exposes.
