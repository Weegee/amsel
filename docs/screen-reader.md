# Use Amsel with a screen reader

Both windows, the call and “Your own servers”, tell Orca and other aids (over AT-SPI) their buttons, fields and texts.

1. Install the accessibility bus: `sudo pacman -S at-spi2-core` (KDE and GNOME have it already).
2. Start your screen reader, for example `orca`.
3. Start a call: `amsel call`.

The question whether to accept a guest, warnings and short notes are read out by themselves.
The buttons of a call stay within reach while they are out of sight.
The keys work as always; “Help” under “More” lists them.

## What stays out

- The secret part of the link. The link is read as far as it is shown.
- What you type into the field for a key of your own server.

## Good to know

- Every program of your session can read the window and press its buttons over AT-SPI, also while no screen reader runs, since it can switch the accessibility bus on by itself. That covers reading the check code, accepting a guest, turning the microphone on and copying the link.
- A button pressed by the screen reader can copy the link only after the window has had your keyboard once.
