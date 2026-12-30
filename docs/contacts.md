# Call contacts who use an iPhone

A contact has the guest page on the home screen of their phone. When you call, their phone shows a notification, and no link has to be sent. This is a first version: it has not been tried on a real iPhone yet.

You need `secret-tool` (package `libsecret`) and an open keyring, such as KWallet or GNOME Keyring.

## Add a contact

1. On the iPhone, open the guest page in Safari, tap “Share” and “Add to Home Screen”. This needs iOS 16.4 or later.
2. On the computer, run this. It shows a code and a link:

   ```sh
   amsel contact add Anna
   ```

3. On the iPhone, open Amsel from the home screen, tap “Add contact” and allow notifications and the camera.
4. Scan the code. If Anna is elsewhere, send her the link instead, to paste there.

Both sides then list each other. `--as NAME` sets the name Anna sees for you. The contact uses the same guest page as your links; to change it, see [your own guest page](guest-page.md).

## Call

```sh
amsel call Anna
```

Anna taps the notification and accepts. The link in the window still works, in case the notification does not arrive.

Anna can also call you from her list, but only while Amsel waits for a guest on your computer. If your address has changed, call Anna once: her phone then knows the new one.

## List and remove

```sh
amsel contact
amsel contact remove Anna
```

If a phone is lost, remove the contact at once.
