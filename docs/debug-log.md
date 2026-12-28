# Find out what went wrong: the debug log

`amsel` writes a debug log. It is on by default and never leaves your computer.

The log is here:

```sh
ls ~/.local/state/amsel/log/
```

`amsel.log` holds one JSON record per line: what happened in a call, how good it was and what failed.
It grows to 5 files of 2 MiB at most, and entries older than 14 days are deleted at start.
If `XDG_STATE_HOME` is set, the folder is below that.

## Read or delete it

```sh
less ~/.local/state/amsel/log/amsel.log
```

To delete it, remove the folder. The next start makes a new one:

```sh
rm -r ~/.local/state/amsel/log
```

The window has no entry for this: Amsel shuts itself off from other programs and files.

## What it leaves out

- Nothing you say or show.
- Links, check codes and network addresses, also with redaction off.
- Passwords, tokens and keys.
- By default also the names of your devices, your user and your computer. Your home folder shows as `~`.

Redaction finds known patterns, so read a log before you pass it on.

## Switch it off or change it

In `~/.config/amsel/amsel.conf`:

```ini
[debuglog]
enabled=false
redact=false
```

`enabled=false` stops all writing. `redact=false` adds device names and leaves paths and names as they are.

For one start only:

```sh
amsel call --page=URL --log-level=debug --log-file=amsel-debug.log
```

Levels: `debug`, `info`, `warning`, `error`, `off`.
The variables `AMSEL_LOG` and `AMSEL_LOG_FILE` do the same.
An option wins over a variable, a variable over the configuration file.
A file you name yourself stays below 2 MiB: when it is full, it starts over.
A file which holds something else is never emptied.
