# Find out what went wrong: the debug log

`amsel` writes a debug log. It is on by default and never leaves your computer.

```sh
amsel log          # where it is and how large
amsel log show     # print all of it, oldest first
amsel log open     # open its folder
amsel log delete   # asks first; -y deletes at once, -n only says what it would do
```

It is in `~/.local/state/amsel/log/`, or below `XDG_STATE_HOME` if that is set.
`amsel.log` holds one JSON record per line: what happened in a call, how good it was and what failed.
It grows to 5 files of 2 MiB at most, and entries older than 14 days are deleted at start.

The window has no entry for this: during a call Amsel shuts itself off from other programs and files.
To pass the log on, write it into one file:

```sh
amsel log show > amsel-debug.jsonl
```

## What it leaves out

- Nothing you say or show.
- Links, check codes and network addresses, also with redaction off.
- Passwords, tokens and keys.
- By default also the names of your devices, your user and your computer. Your home folder shows as `~`.

Redaction finds known patterns, so read a log before you pass it on.

## The Android app

The app writes a log of its own, inside its private storage, at most 2 files of 1 MiB. Entries older than 14 days are deleted at start.
It holds what happened in calls, the values every five seconds and troubles; never a link, check code, address or name of a device.

To pass it on or delete it: “More” or “Settings”, then “How the call is doing”, then “Share log” or “Delete log”.
There is no switch to turn it off.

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
amsel call --log-level=debug --log-file=amsel-debug.log
```

Levels: `debug`, `info`, `warning`, `error`, `off`.
The variables `AMSEL_LOG` and `AMSEL_LOG_FILE` do the same.
An option wins over a variable, a variable over the configuration file.
A file you name yourself stays below 2 MiB: when it is full, it starts over.
A file which holds something else is never emptied.
