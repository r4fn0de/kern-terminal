# Security policy

## Supported versions

Kern is pre-1.0 and ships from `main`. Only the latest commit on `main` gets
security fixes; there are no maintained release branches yet.

## Reporting a vulnerability

Do not open a public issue. Report it privately by email to
<rafaelporto45rt5@Proton.me>, or through GitHub's
[private vulnerability reporting](https://github.com/r4fn0de/kern-terminal/security/advisories/new)
when it is enabled for the repository.

Include:

- the commit or version you tested;
- macOS version and machine (Apple silicon or Intel);
- what an attacker gains, and the steps to reproduce it;
- any proof of concept, log, or escape-sequence capture.

You get an acknowledgement as soon as the report is read, then updates while it
is investigated. There is no bug bounty; credit is given in the fix if you want
it.

## Scope

In scope:

- the escape-sequence parser and the private OSC handlers (`OSC 133`,
  `OSC 7501`, `OSC 7577`);
- the program-resume token and mac check, and anything that could make Kern
  run a command the user did not ask for;
- the plugin sandbox, permission checks, and Git install path;
- the control socket and its permission model;
- shell integration scripts.

Out of scope:

- vulnerabilities in upstream [Rune](https://github.com/anomalyco/rune),
  ghostty-vt, or other dependencies: report them to those projects;
- a local user with write access to your config files or to
  `workspace.json`, which is already equivalent to shell access;
- plugins you installed yourself and gave sensitive permissions to.

## Hardening notes

The terminal is a trust boundary: anything printed by a remote host, a log
file, or a dependency is untrusted text. Kern's resume protocol only accepts
reports that prove they saw the per-pane token, and sensitive plugin
permissions are approved per plugin in Settings → Plugins.
