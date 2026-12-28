// SPDX-License-Identifier: GPL-3.0-or-later
//! The sheet over the window: the check code of the call, or the help. The call goes on behind it.

use gettextrs::gettext;
use gtk::prelude::*;

pub struct Sheet {
    pub card: gtk::Box,
    title: gtk::Label,
    code: gtk::Box,
    pub digits: gtk::Label,
    pub checked: gtk::Button,
    help: gtk::ScrolledWindow,
    pub close: gtk::Button,
}

/// A line of running text, wrapped and aligned at the start.
fn words(content: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(content));
    label.set_wrap(true);
    label.set_max_width_chars(48);
    label.set_xalign(0.0);
    label
}

/// What a person without any knowledge of the technology needs to know.
fn help() -> [(String, String); 10] {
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
                "They go away after a few seconds so that you see more. Move the mouse or press a key and they are back. Under “More” you can keep them on the screen.",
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

impl Sheet {
    pub fn new() -> Sheet {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
        card.add_css_class("card");
        card.set_halign(gtk::Align::Center);
        card.set_margin_top(24);
        card.set_margin_bottom(24);
        card.set_visible(false);
        let title = words("");
        title.add_css_class("title");
        card.append(&title);

        let code = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let digits = gtk::Label::new(None);
        digits.add_css_class("digits");
        code.append(&digits);
        code.append(&words(&gettext(
            "Read the digits to each other. If they are the same on both sides, nobody listens in on the way. If they differ, hang up.",
        )));
        let checked = gtk::Button::with_label(&gettext("Checked, the digits match"));
        checked.add_css_class("suggested-action");
        code.append(&checked);
        card.append(&code);

        let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for (heading, body) in help() {
            let heading = words(&heading);
            heading.add_css_class("heading");
            heading.set_margin_top(10);
            text.append(&heading);
            text.append(&words(&body));
        }
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_vexpand(true);
        scroll.set_size_request(440, 200);
        scroll.set_child(Some(&text));
        card.append(&scroll);

        let close = gtk::Button::with_label(&gettext("Close"));
        close.set_halign(gtk::Align::End);
        card.append(&close);
        Sheet { card, title, code, digits, checked, help: scroll, close }
    }

    /// Shows the check code, or else the help.
    pub fn show(&self, code: bool) {
        self.title.set_text(&if code { gettext("Check code") } else { gettext("Help") });
        self.code.set_visible(code);
        self.help.set_visible(!code);
        self.card.set_valign(if code { gtk::Align::Center } else { gtk::Align::Fill });
        self.card.set_visible(true);
        let first = if code { &self.checked } else { &self.close };
        first.grab_focus();
    }

    pub fn hide(&self) {
        self.card.set_visible(false);
    }
}
