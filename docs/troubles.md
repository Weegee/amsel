# Find a fault, save a report

Amsel repairs most faults by itself. If one stays, a report shows what happened in the last ten minutes of the call.

Both reports of one call carry the same random name under `calls`, so they can be put together.

## The browser hides its network address

The guest page says so if nothing answered and the browser offered no address of its own. Often the browser then forbids UDP, which Amsel needs.

1. Look in the browser for the setting “WebRTC IP handling policy”.
2. Choose another value than “Disable non-proxied UDP”.
3. Tap “Try again”.

An extension or a VPN add-on of the browser can set the same: switch it off for this page. Or open the link in another browser, or in the Amsel app for Android.

If that does not help, ask for a new link. Some settings only hide the address and still allow UDP: then the link has expired, or the network blocks calls.

This is most likely what happens in Vanadium, the browser of GrapheneOS. It is not yet confirmed there with another value of the setting.

## On your computer

1. During the call, click “More”, then “How the call is doing”. The key I does the same.
2. Click “Copy the report”.
3. Paste it into a message and read it before you send it. It is plain text.

From a terminal, while the call or its window is open:

```sh
amsel report > report.json
```

The report is gone once Amsel is closed.

## In the Android app

1. During a call, tap “More”, then “How the call is doing”. Before or after a call: “Settings” on the start page, then the same button.
2. Tap “Share report” and choose where to send it.

“Advanced” on that page shows the live values over the picture.
The report is that of the running or the last call. It is gone once Android has closed Amsel.

## On the guest page

1. Tap “More”, or after the call the gear at the top right.
2. Open “Report a problem”. You see the whole report.
3. Tap “Send to the other side”. The report goes through the running call, encrypted like picture and sound.
4. If the call is over, tap “Share the report” or “Save the report” instead.

The other side gets both reports with `amsel report`; the one of the guest is under `guest`.

## What is in it

- Numbers such as data rate, delay and loss, every five seconds.
- What went wrong, what Amsel tried and whether it helped.
- The kind of browser, system and network, for example “firefox”, “wlan”, “tunnel” (a VPN) or “internet-v6”.

Never in it: link, key, check code, address, name, picture or sound. Nothing is sent by itself.

## “XDG_RUNTIME_DIR is not set”

Without this variable of your login there is no report. Start Amsel from your desktop or a terminal of your own login, not with `sudo` or `su`.
