# Program resume (OSC 7577)

A program running in a terminal can tell it how to start again later. Kern
implements the [Program Resume Protocol](https://www.superlogical.com/rex/docs/build/program-resume)
(OSC 7577): it verifies reports, keeps one record per pane, persists it with the
session, and runs it only when you ask and the program is trusted.

## The trust chain

1. Each pane's session generates a random **token** (32 characters of
   `A-Z a-z 0-9 _ -`) and puts it in the environment of the first process as
   `OSC7577_TOKEN`. A child terminal or multiplexer must make its own token; the
   token is never passed on.
2. A program that wants to be resumable sends a report whose **mac** proves it
   saw the token:

   ```text
   OSC 7577 ; pid=4242:time=1795543200:argv=bnZpbQ==,LVM=:mac=<64 hex> ST
   ```

   `mac` is the SHA-256 of the body before `:mac=` plus `:` plus the token, in
   hex. It is a plain hash, not an HMAC.
3. Kern recomputes the hash and ignores the report if it differs, if `time` is
   more than 60 seconds away from its clock, or if it is older than the last
   accepted report from the same pid.
4. A verified report becomes the pane's record. It is replaced by the next
   accepted report and removed by `clear=1`. A verified report Kern rejects
   (bad argv, an unimplemented `need` key, …) also removes that owner's record,
   so a stale command is never resumed in place of a newer one.

Because the token is required, dumped files, tailed logs, and remote output over
`ssh` cannot register a resume command. The token is readable by other
processes of the same user, so it protects against untrusted *text*, not a
compromised account.

## Report fields

| Key | Required | Meaning |
| --- | --- | --- |
| `pid` | yes | the process the command brings back; used for validation and record lifetime, not as security |
| `time` | yes | seconds since the Unix epoch when the report was made |
| `mac` | yes, last | the hash described above |
| `argv` | unless `clear` | base64 elements joined by `,`; the command, one argument per element |
| `cwd` | no | base64 absolute working directory |
| `clear` | no | `1` removes the record |
| `need` | no | keys the terminal must implement; unknown ones reject the report |

Limits: at most 64 argv elements, 4096 bytes per element and for `cwd`, valid
UTF-8 without control characters, and a first element that is a bare command
name or an absolute path.

## Resuming

Records are saved in `workspace.json` with the pane and restored on the next
launch. Kern never resumes automatically. When you ask:

```sh
kern-terminal resume        # focused pane
kern-terminal resume -p 2
```

or run **Resume Saved Program** from the command palette, Kern checks that the
program's name is in `resume_trust`:

```conf
resume_trust = claude,nvim
```

Names are the file name of the first argv element (`/opt/homebrew/bin/nvim` is
`nvim`). With an empty list (the default) nothing resumes. If the record has a
`cwd` that no longer exists, the resume is refused.

The command runs in a **new tab** as that pane's first process, with the
recorded working directory. It does not go through a shell, so every element
reaches the program as one argument, unchanged.

## What is not restored

The program's environment, shell variables, history, stopped jobs, and any
process between the shell and the program. The resumed program starts in a
fresh environment, without the shell's startup files. When it exits, the tab
holds an exited process; close it or reopen a shell there.

## Security notes

- A record is a command Kern may run as you later. Treat `workspace.json` like
  a shell startup file: it can contain secrets in argv.
- Only resume programs you recognize. The `resume_trust` list is the deliberate
  opt-in; do not add a generic shell or interpreter (`sh`, `python`) that can be
  told to run anything.
- The protocol revision implemented here is 0.5 (2026-11-25).
