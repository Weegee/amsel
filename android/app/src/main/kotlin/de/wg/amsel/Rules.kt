// SPDX-License-Identifier: GPL-3.0-or-later
// Written by tools/build-troubles.py from core/troubles.json; “make page” after a change.
package de.wg.amsel

enum class Level { STOP, CARD, HINT }

/** One trouble of core/troubles.json: the lower its rank, the more it weighs. */
class Rule(val id: String, val rank: Int, val level: Level, val title: Int, val text: Int, val technical: Int)

val RULES = listOf(
    Rule("keys-refused", 0, Level.STOP,
        R.string.trouble_keys_refused_title, R.string.trouble_keys_refused_text, R.string.trouble_keys_refused_technical),
    Rule("call-lost", 1, Level.STOP,
        R.string.trouble_call_lost_title, R.string.trouble_call_lost_text, R.string.trouble_call_lost_technical),
    Rule("network-changed", 2, Level.CARD,
        R.string.trouble_network_changed_title, R.string.trouble_network_changed_text, R.string.trouble_network_changed_technical),
    Rule("interrupted", 3, Level.CARD,
        R.string.trouble_interrupted_title, R.string.trouble_interrupted_text, R.string.trouble_interrupted_technical),
    Rule("microphone-silent", 4, Level.CARD,
        R.string.trouble_microphone_silent_title, R.string.trouble_microphone_silent_text, R.string.trouble_microphone_silent_technical),
    Rule("picture-stuck", 5, Level.CARD,
        R.string.trouble_picture_stuck_title, R.string.trouble_picture_stuck_text, R.string.trouble_picture_stuck_technical),
    Rule("decoder-failed", 6, Level.STOP,
        R.string.trouble_decoder_failed_title, R.string.trouble_decoder_failed_text, R.string.trouble_decoder_failed_technical),
    Rule("encoder-stuck", 7, Level.CARD,
        R.string.trouble_encoder_stuck_title, R.string.trouble_encoder_stuck_text, R.string.trouble_encoder_stuck_technical),
    Rule("loss", 8, Level.CARD,
        R.string.trouble_loss_title, R.string.trouble_loss_text, R.string.trouble_loss_technical),
    Rule("loss-out", 9, Level.CARD,
        R.string.trouble_loss_out_title, R.string.trouble_loss_out_text, R.string.trouble_loss_out_technical),
    Rule("delay", 10, Level.HINT,
        R.string.trouble_delay_title, R.string.trouble_delay_text, R.string.trouble_delay_technical),
    Rule("network-narrow", 11, Level.HINT,
        R.string.trouble_network_narrow_title, R.string.trouble_network_narrow_text, R.string.trouble_network_narrow_technical),
    Rule("device-busy", 12, Level.HINT,
        R.string.trouble_device_busy_title, R.string.trouble_device_busy_text, R.string.trouble_device_busy_technical),
    Rule("picture-small", 13, Level.HINT,
        R.string.trouble_picture_small_title, R.string.trouble_picture_small_text, R.string.trouble_picture_small_technical),
    Rule("link-outdated", 14, Level.HINT,
        R.string.trouble_link_outdated_title, R.string.trouble_link_outdated_text, R.string.trouble_link_outdated_technical),
    Rule("vpn-closed", 15, Level.HINT,
        R.string.trouble_vpn_closed_title, R.string.trouble_vpn_closed_text, R.string.trouble_vpn_closed_technical),
    Rule("vpn-unheard", 16, Level.HINT,
        R.string.trouble_vpn_unheard_title, R.string.trouble_vpn_unheard_text, R.string.trouble_vpn_unheard_technical),
    Rule("nobody-heard", 17, Level.HINT,
        R.string.trouble_nobody_heard_title, R.string.trouble_nobody_heard_text, R.string.trouble_nobody_heard_technical),
).associateBy { it.id }
