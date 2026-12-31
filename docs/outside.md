English | [Deutsch](de/outside.md)

# Call someone outside your network

Start the call as always: `amsel call`. The link opens the [guest page](guest-page.md).

Amsel tries every way by itself: your home network, IPv6, and your router, which it asks to open the port. If the router does not, Amsel asks a public server of Cloudflare from where the internet sees you, also if your guest turns out to be at home with you. That server learns your IP address and nothing else.

If your router keeps guests out, you and your guest also tell each other your addresses at a public meeting place: two servers of the open network Nostr, `offchain.pub` and `relay.hivescope.xyz`. Then you call each other directly. Your guest goes there only if there is no direct way after two seconds, and first asks the server of Cloudflare from where the internet sees them. So Cloudflare learns the IP address of your guest too.

- They see the internet addresses of you and your guest and the time, and that the two belong together.
- They do not see the addresses inside the message, the link, your names, or picture and sound. Once you are connected, nothing more goes there.
- To switch all public servers off, for you and for guests with your link: `amsel relay only on`. On the phone, turn on “Use only your own relays” under “Manual: own relays”.
- It does not help in most mobile and company networks. There you need a server of your own, see below.

## Let guests through your firewall

If ufw or firewalld runs on your computer, it probably keeps guests out, also in your own Wi-Fi. Amsel notices this before the call:

1. Choose “Allow” in the window and type your password.

That is needed once. The rule stays, opens UDP port 27843 alone and lets guests in from home networks only. Nothing changes without your password.

With ufw, a guest in your own Wi-Fi who uses the Android app gets in without the rule, with firewalld only in some zones, such as “home”. A guest in the browser needs it.

| In the terminal | Does |
|---|---|
| `amsel firewall` | shows whether guests get in |
| `amsel firewall allow` | the same as “Allow” |
| `amsel firewall allow --internet` | lets guests in from the internet as well; needed if they reach you through a port your router opens |
| `amsel firewall remove` | removes the rule again; do this before you uninstall Amsel |

Amsel changes no other firewall, such as your own rules for nftables. There a server of your own helps, see below. If Amsel is not installed as a package, `amsel firewall allow` names the command which sets the rule by hand.

## If your guest sees “No connection”

1. Run `amsel firewall`. If guests do not get in, let them in as described above.
2. Open the settings page of your router and look for “port forwarding” or “UPnP”. If there is a switch which lets a device open ports by itself, turn it on for your computer.
3. Call again with a new link.
4. If that does not help, set up a server of your own. One of these is enough:

| Server | Helps | You need |
|---|---|---|
| `turn` | in every network, also mobile and company networks; the encrypted call passes it | a TURN server such as coturn |
| `cloudflare` | like `turn` | an account at Cloudflare |
| `amsel` | behind most home routers; picture and sound do not pass it | a computer with a public address |
| `stun` | if you forward a port at your router yourself | a STUN server |

Only you set this up, never your guest. Picture and sound are encrypted from end to end on every way, but your router, these servers and the networks in between can see internet addresses and times, also while Amsel is still looking for the way.

## If you or your guest use a VPN

1. Allow the local network in the settings of the VPN, in Mullvad “Local network sharing”. Then a call in the same Wi-Fi works.
2. Turn the VPN on before you make the link, and leave it as it is during the call.
3. If a guest in another network or one who uses Firefox with a VPN does not get through, set up a server from the table above.

With a VPN, Amsel tells a guest only your address in the home network and the one of the VPN, never the public address the VPN hides.

## Add a server

1. Open the window: `amsel relay window`
2. Choose the kind and type the address and the key. The key goes into the keyring of your desktop.
3. Press “Check and add”.

Amsel tries the server at once and adds it only if it works. With “Use only your own servers” it never asks a public server, nor the meeting place.

The same works in the terminal: `amsel relay add turn turn.example.org` adds a server, `amsel relay --help` shows the rest.

### On the phone

1. Tap the gear, “Settings”, on the start page, then “Manual: own relays”.
2. Choose the kind and type the address and the key. The key stays encrypted on the phone.
3. Tap “Check and add”.

Without this, the app asks your router and the public servers, as on the computer. Relays are kept on each device by itself. In mobile networks mostly only `turn` or `cloudflare` helps.

### TURN server

Turn on access by key. For coturn this is in `turnserver.conf`:

```
use-auth-secret
static-auth-secret=KEY
realm=example.org
```

If the configuration forbids addresses with `denied-peer-ip`, also add the address of the server as `allowed-peer-ip`, since you and your guest meet there.

To hide from the network what Amsel asks the server, give the server a certificate with an ECDSA key:

```
cert=/etc/coturn/cert.pem
pkey=/etc/coturn/key.pem
```

Amsel then speaks DTLS to it by itself; `amsel relay check` tells you if it cannot. Picture and sound are encrypted in either case.

Your guest gets access for one day with the link, never the key. A server with a fixed name and password does not work, since the password would have to be in the link. For networks which only let web pages through, the server also needs a certificate and TLS on port 443; this way is not tried yet.

### Cloudflare

1. Create a TURN key in the dashboard of Cloudflare under “Realtime”.
2. Open `amsel relay window` and choose “Cloudflare account”.
3. Paste the ID and the API token of the key, then press “Check and add”.

Cloudflare may charge you above its free amount. This is built after its documentation and not tried with a real account yet.

### Amsel's own relay

1. On your computer, in the folder of Amsel, build it: `make relay`
2. Copy `target/release/amsel-relay` to `/usr/local/bin/` on the server.
3. Copy `data/amsel-relay.service` to `/etc/systemd/system/` there.
4. Open UDP 3478 and UDP 40000 to 40099 in the firewall of the server, with ufw: `sudo ufw allow 3478/udp && sudo ufw allow 40000:40099/udp`. Some providers have a second firewall on their website.
5. Start it: `sudo systemctl enable --now amsel-relay`
6. On your computer: `amsel relay add amsel relay.example.org`

These steps are not tried on a rented server yet. For one call alone `--relay=HOST` does the same.

## If there is still no call

| If | Then |
|---|---|
| The clock of your guest is more than 15 minutes fast | Your guest sets it by the internet; the meeting place refuses messages from the future |
| Your router opens ports, but nobody gets through | Your firewall may let in home networks only: `amsel firewall allow --internet` |
| You have forwarded a port yourself | Forward UDP port 27843, which Amsel always uses, or call with `--port=PORT`; if Amsel does not find your public address, add `--address=203.0.113.7` with the one your router shows |
| Guests stay out although you have chosen “Allow” | A rule of your own may turn them away first: `sudo ufw status numbered` |
| You call with `--port=PORT` | The rule of Amsel is for port 27843 alone. Amsel names the command for the other port |
| Amsel says that your server does not answer | Check the service and the firewall of the server |
| The page says the link is from an older version | Update the page together with Amsel |
