# Changelog

## 0.2.0 (unreleased)

- A broken packet or a decoder error no longer ends the call; only the picture pauses briefly.
- A link expires after 60 minutes if nobody joins. Strangers cost little time, and error messages never repeat the secret of a link.
- The program gives up rights it does not need: no personal files, no TCP, no other programs.
- `make check` checks the dependencies, and `make fuzz` tries what strangers send with random data.
- The guest page runs only its own script and does not work inside another page.
- The program no longer wakes up 100 times a second during the whole call without --json.
- Guest page: a new link in the open tab works. Errors name the cause and a way out, with a button to try again. A guest without a camera can join with sound only.
- A break of the connection is shown on both sides, and the guest page connects again by itself, also after a change of network. The call is given up after 30 seconds.
- On a narrow network the picture keeps moving and only gets less sharp, sound goes first, and the data rate stays within its limit.
- After lost packets the picture is back sooner, and a guest cannot force one full picture after the other.
- Lost sound packets are bridged, and in pauses almost no sound is sent.
- Cameras which deliver the full size only as JPEG are used at full size, dim light lowers the frame rate, and a camera which cannot be opened is named with a way out.
- --stats, --json and the summary tell delay, loss, rates and how the guest is reached, and the program says why a picture is less good.
