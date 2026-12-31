# Contacts in the window on the PC

Who: the owner of the computer, who calls a few fixed contacts and adds one rarely.
Main tasks: call somebody; add somebody by a code their phone scans; remove somebody.
Not in it: search, groups, messages, waiting for calls in the background.

| Variant | Structure | Bet |
|---|---|---|
| A, built, recommended | a window of its own with the list; adding is two steps of their own (name, code) | the list stays calm, calling is one press |
| B | list and form on one page, as with your own servers | adding takes one step less, the page is longer |
| C | contacts on the waiting page, below the link | a call without opening anything, but the start page holds two tasks |

Predicted pick: A. The user picks before the release; until then A is built.

The pictures are not kept in the repository. A is the program itself:
`make check-window-contacts-light` (or `-dark`) takes them into `target/e2e/window/`.
B and C are drawings in [variants.html](variants.html), the variant behind `#`.

Why A does not sit inside the call window: that process is locked in and cannot reach the
keyring or start a call. The window for contacts is a process of its own, as the one for servers is.
