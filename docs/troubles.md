# Find a fault, save a report

Amsel repairs most faults by itself. If one stays, a report shows what happened in the last ten minutes of the call.

Both reports of one call carry the same random name under `calls`, so they can be put together.

## On your computer

1. Leave the call or its window open. The report is gone once Amsel is closed.
2. Save the report from a second terminal:

   ```sh
   amsel report > report.json
   ```

3. Read it before you pass it on. It is plain text.

## On the guest page

1. Tap “More”.
2. Open “Report a problem”. You see the whole report.
3. Tap “Send to the other side”. The report goes through the running call, encrypted like picture and sound.
4. If the call is over, tap “Share the report” or “Save the report” instead.

The other side gets both reports with `amsel report`; the one of the guest is under `guest`.

## What is in it

- Numbers such as data rate, delay and loss, every five seconds.
- What went wrong, what Amsel tried and whether it helped.
- The kind of browser, system and network, for example “firefox” or “internet-v6”.

Never in it: link, key, check code, address, name, picture or sound. Nothing is sent by itself.

## “XDG_RUNTIME_DIR is not set”

Without this variable of your login there is no report. Start Amsel from your desktop or a terminal of your own login, not with `sudo` or `su`.
