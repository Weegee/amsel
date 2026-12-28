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
3. Tap “Share the report” or “Save the report”.

## What is in it

- Numbers such as data rate, delay and loss, every five seconds.
- What went wrong, what Amsel tried and whether it helped.
- The kind of browser, system and network, for example “firefox” or “internet-v6”.

Never in it: link, key, check code, address, name, picture or sound. Nothing is sent by itself.
