# Sharing a device

The hub is a web page, so any device can be opened from any browser: a teammate's laptop, a client's phone, your own
tablet. The screen is live, with sound, touch, mouse and keyboard.

<img src="screens/share.webp" alt="An x86Sim iPhone opened in a phone-sized browser window through a share link" width="100%">

## Send a link

In the hub, press **Share** beside a device. Pick what the link may do, and copy it or show its QR code.

| Link | They can |
|---|---|
| **View** | watch |
| **Control** | watch, tap, type, install apps and use the device's tools |
| **Agent** | let an AI agent use the device ([For AI agents](AGENT-TOOLS.md#from-another-machine)) |

A link can be limited to one device and end after a time you choose. You can revoke it in the same place.

In a terminal:

```sh
x86sim serve link --phone work --ttl 2h              # watch one device for two hours
x86sim serve link --phone work --ttl 2h --control    # use it, too
```

## Reach it from elsewhere

The hub listens on your own computer only, until you open a way in:

```sh
x86sim serve --bg --tailscale      # your own Tailscale network
x86sim serve --bg --funnel         # anyone with the link, through Tailscale
x86sim serve --bg --cloudflared    # anyone with the link, through Cloudflare
x86sim serve status                # the addresses
x86sim serve stop
```

Tailscale and Cloudflare bring HTTPS. The hub's **Share** page turns them on and off as well.

`--listen 0.0.0.0:7380` opens the hub on your local network, but without HTTPS. Browsers then show a simpler picture
and give no microphone, so prefer Tailscale.

## Is it safe?

- Every address needs the token in its link. Only a browser on your own computer, and you on your own Tailscale network,
  get in without one.
- A view link can't touch anything.
- A control link can use your devices. It can't change your computer's settings.
- Signing in to Apple and installing software work only in a browser on your own computer.
- Give a **full** agent link only to an agent you would let run commands as you.

## On a phone

The page fits a phone's screen. Fingers touch, two fingers pinch and rotate, and Home, the App Switcher, the keyboard
and sound are below the picture.

## More

Named Cloudflare tunnels, Cloudflare Access, stream quality, the microphone and tools made for other simulators:
[The device screen, locally and shared](reference/USAGE.md#the-device-screen-locally-and-shared).
