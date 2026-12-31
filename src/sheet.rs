// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window explains: the help and the introduction.

use gettextrs::gettext;

use crate::icons;

pub const STEPS: usize = 4;

/// What a person without any knowledge of the technology needs to know.
pub fn help() -> [(String, String); 10] {
    [
        (
            gettext("What is this?"),
            gettext(
                "A video call for two people. You make a link here and send it to one person. They open it in a browser or in Amsel. Nobody needs an account.",
            ),
        ),
        (
            gettext("Starting"),
            gettext(
                "Press “Copy link” and send the link with any messenger. When your guest arrives, press “Accept”. Only from then on can the other person see and hear you.",
            ),
        ),
        (
            gettext("The buttons"),
            gettext(
                "“Microphone” switches your sound off and on, “Camera” your picture. “Hang up” ends the call. The buttons are at the bottom of the picture. Under “More”, the button with three dots, you choose camera, microphone and speaker and find this help.",
            ),
        ),
        (
            gettext("The buttons are gone"),
            gettext(
                "They go away after a few seconds so that you see more. Move the mouse or press a key and they are back. Under “More”, or before a call under “Settings”, you can keep them on the screen.",
            ),
        ),
        (
            gettext("The two pictures"),
            gettext(
                "The small picture is you. Click it to see yourself large, click the small picture again to switch back. You can drag it into any corner.",
            ),
        ),
        (
            gettext("Is anyone listening in?"),
            gettext(
                "Click “Check” at the top left, next to the small padlock. You see six digits, and so does your guest. One of you reads them aloud, the other compares. Same digits: all is well, press “Checked”. Different digits: hang up. Do this in every new call.",
            ),
        ),
        (
            gettext("We cannot hear or see each other"),
            gettext(
                "Look at the buttons: a red button is switched off, click it. Turn up the volume. Under “More” you can choose another microphone, camera or speaker.",
            ),
        ),
        (
            gettext("No connection, or it stutters"),
            gettext(
                "Try another internet connection, for example another Wi-Fi, or move closer to the box which brings the internet into your home (the router). Switching your camera off needs much less data. If nothing helps, make a new link.",
            ),
        ),
        (
            gettext("Calling again"),
            gettext("A link is meant for one call. For another call, make a new link."),
        ),
        (
            gettext("What is stored, who knows what?"),
            gettext(
                "Picture and sound are encrypted from your device to the other one. The network still sees who calls whom, when, and how much data flows. Amsel only remembers on your computer that you saw the introduction, and your two settings.",
            ),
        ),
    ]
}

/// The introduction: title, words and what is shown below them, for the steps from 1 to `STEPS`.
pub fn step(number: usize) -> (String, String, &'static [&'static str]) {
    match number {
        1 => (
            gettext("Send the link"),
            gettext("Copy it and send it to one person. They open it in a browser; nothing to install."),
            &[],
        ),
        2 => (
            gettext("Buttons in the call"),
            gettext("They hide after four seconds. Move the mouse or press a key and they are back."),
            &[icons::MIC, icons::VIDEOCAM, icons::MORE_HORIZ, icons::CALL_END],
        ),
        3 => (
            gettext("Check and help"),
            gettext(
                "Click “Check” next to the lock and compare the digits with your guest. Under “More” you find the help, camera, microphone and speaker. Before a call the help is under “Settings”.",
            ),
            &[icons::MORE_HORIZ],
        ),
        _ => (
            gettext("Call without a link"),
            gettext(
                "Under “Contacts” you add somebody once, whose phone scans a code. After that a call makes their phone ring.",
            ),
            &[icons::PERSON],
        ),
    }
}
