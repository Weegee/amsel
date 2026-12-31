# Call contacts who use an iPhone

A contact has the guest page on the home screen of their phone. When you call, their phone shows a notification, and no link has to be sent. This is a first version: it has not been tried on a real iPhone yet.

You need `secret-tool` (package `libsecret`) and an open keyring, such as KWallet or GNOME Keyring.

## In the window

Choose “Contacts” in the sidebar of the start window, or run `amsel contact window`.

1. On the iPhone, open the guest page in Safari, tap “Share” and “Add to Home Screen”. This needs iOS 16.4 or later.
2. On the computer, choose “Add contact”, enter their name and yours, then “Show code”.
3. On the iPhone, open Amsel from the home screen, tap “Contacts”, then “+”, and scan the code, or use “Copy link” and send it. Both are valid for 60 minutes.

“Call” opens the call window, which says whether the notification left. “Remove” forgets the contact; “Undo” brings it back until you close the window.

If you copied the link of the start window before, that window stays open, so that your guest can still come. Close it before you add a contact.

## Add a contact in the terminal

1. On the iPhone, open the guest page in Safari, tap “Share” and “Add to Home Screen”. This needs iOS 16.4 or later.
2. On the computer, run this. It shows a code and a link:

   ```sh
   amsel contact add Anna
   ```

3. On the iPhone, open Amsel from the home screen, tap “Contacts”, then “+”, and allow notifications and the camera.
4. Scan the code. If Anna is elsewhere, send her the link instead, to paste there.

Both sides then list each other. `--as NAME` sets the name Anna sees for you. The contact uses the same guest page as your links; to change it, see [your own guest page](guest-page.md).

## Call

```sh
amsel call Anna
```

Anna taps the notification and accepts. The link in the window still works, in case the notification does not arrive.

Anna can also call you: “Contacts”, then the camera beside your name. That works only while Amsel waits for a guest on your computer. If your address has changed, call Anna once: her phone then knows the new one.

## Back up and restore

iOS may delete what an app on the home screen has stored. A backup brings the contacts on the iPhone back.

1. In Amsel on the iPhone, tap “Contacts”, then “Save a backup” below the list.
2. Type a password twice, at least 12 characters, and tap “Encrypt the backup”.
3. Tap “Save the file” and keep it outside Amsel, for example in the Files app.

To restore, tap “Restore from a file” in the same place, choose the file and type its password. Amsel asks before it replaces a contact which is already in the list; contacts which are not in the file stay.

A restored contact can be called from the phone. If the app's storage was deleted, that contact cannot ring the phone any more: remove it on the computer and add each other again.

Without the password nobody can open the file. It holds the keys of your contacts, so give it to nobody.

## With the Android app

1. Tap “Contacts” on the start page, then “Add contact” or the plus at the top.
2. Enter their name and yours, then tap “Show code”.
3. On the iPhone, open Amsel from the home screen, tap “Contacts”, then “+”, and scan the code, or paste the link you sent. Keep Amsel open until it says the contact is added: after sending the link, come back to it.

The camera next to a name calls: the app shows the waiting page and sends the notification. Tap the name for “Remove contact”.

A contact can call you only while Amsel on your phone waits for a guest. The keys stay on the phone, sealed with the Android Keystore, and are not in any backup.

## List and remove

```sh
amsel contact
amsel contact remove Anna
```

If a phone is lost, remove the contact at once.
