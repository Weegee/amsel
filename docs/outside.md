English | [Deutsch](de/outside.md)

# Call someone outside your network

Amsel first asks your router to open the port for the call. If the router does not do that, a relay helps: a small program on a computer with a public address. It tells Amsel from where your guest calls. Picture and sound do not pass it, and it stores nothing.

`URL` is the https address where your guest page lies.

## Without a relay

1. Open the settings page of your router and look for “port forwarding” or “UPnP”. If there is a switch which lets a device open ports by itself, turn it on for your computer.
2. Start the call: `amsel call --page=URL`

If Amsel says that the router has not opened the port, use a relay or forward a UDP port yourself. `203.0.113.7` stands for the public address of your router, which its settings page shows:

```sh
amsel call --page=URL --address=203.0.113.7 --port=40000
```

## Set up a relay

You need a computer with a fixed public address, such as a small rented server. These steps are not tried on a rented server yet.

1. On your computer, in the folder of Amsel, build it: `make relay`
2. Copy `target/release/amsel-relay` to `/usr/local/bin/` on the server.
3. Copy `data/amsel-relay.service` to `/etc/systemd/system/` there.
4. Open UDP 3478 and UDP 40000 to 40099 in the firewall of the server, with ufw: `sudo ufw allow 3478/udp && sudo ufw allow 40000:40099/udp`. Some providers have a second firewall on their website.
5. Start it: `sudo systemctl enable --now amsel-relay`
6. Call through it, with the name or address of your server: `amsel call --page=URL --relay=relay.example.org`

Amsel says so if the relay does not answer. To use other ports than these, see `amsel-relay --help`.

## If there is still no call

| If | Then |
|---|---|
| The router has opened the port, or Amsel says that it has not although it should | A firewall on your own computer may be in the way. Use a relay, or open one port there and call with it. With ufw: `sudo ufw allow 40000/udp`, then `amsel call --page=URL --port=40000` |
| Amsel says that the relay does not answer | Check the service and the firewall of the server |
| The guest is in a mobile or company network and waits in vain | Try another network: some give every connection another port, and no relay of this kind gets through |
| The page says the link is from an older version | Update the page together with Amsel |
