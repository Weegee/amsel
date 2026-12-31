English | [Deutsch](de/guest-page.md)

# Use your own guest page

Your links open <https://amsel-app.github.io/> unless you name another page. Do this only if you want to host the page yourself.

## Put the page online

Copy the files of `web/` (without the folders `mlkem/` and `moved/`) to any web space with https. Take them from the same version as your Amsel, and copy them again after every update.

## On the computer

While the window waits for your guest, click “Settings” at the left, then “Guest page”. Enter the address and click “Save”. The link changes at once; copy it again if you sent the old one. “Restore default” and “Save” go back to the page above. The row is missing for a call to a contact, and where `--page` or `AMSEL_PAGE` names the page.

Or add to `~/.config/amsel/amsel.conf`:

```ini
[call]
page=https://example.org/amsel/
```

For one call, use `amsel call --page=URL`. The variable `AMSEL_PAGE` sets it for one shell. `--page` wins over `AMSEL_PAGE`, which wins over the file.

## On the phone

1. On the start page, tap the gear, “Settings”. In a call, it is under “More”.
2. Tap “Guest page” and enter the address.
3. Tap “Save”.

“Restore default” goes back to the page above.

A tap on a link to your own page does not open the app. Tap “Paste a link” on the start page or share it to Amsel.
