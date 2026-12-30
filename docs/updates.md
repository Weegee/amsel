# Update the Android app

From 0.7.0 on the app looks for a newer version when you start it. If there is one, a notice appears on the start page. A call always comes first.

## Install an update

1. Tap “Update” in the notice.
2. The first time: tap “Open settings”, allow Amsel to install apps, then go back.
3. Wait until Amsel closes, then open it again.

If Android asks whether to update, confirm it. If something goes wrong, your version stays.

“Later” hides the notice until the app has ended.

## Switch it off

1. Tap “Settings” on the start page.
2. Untick “Check for updates at start”.

Then the app does not ask at all. “Check now” on the same page still looks when you tap it.

## What GitHub sees

The app asks github.com for the latest release, and loads the update from GitHub. GitHub sees your internet address and that the request comes from “Amsel”. Nothing else about you or your phone is sent.

## What is checked

The app loads over HTTPS from GitHub only and compares the file with the checksum of the release. Android installs it only if it is signed with the same key as your app and is not older.
