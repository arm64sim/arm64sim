# Using x86Sim

Everything on this page works two ways: with the mouse in the **hub**, and with the `x86sim` command in a terminal.

- [The hub](#the-hub)
- [Touch, mouse and keyboard](#touch-mouse-and-keyboard)
- [Apps](#apps)
- [Screenshots, video and sound](#screenshots-video-and-sound)
- [Set the scene](#set-the-scene)
- [Hardware the simulator lacks](#hardware-the-simulator-lacks)
- [Folding, watches and TVs](#folding-watches-and-tvs)
- [Copies, saved devices and starting over](#copies-saved-devices-and-starting-over)
- [Graphics](#graphics)
- [The command line](#the-command-line)

## The hub

<img src="screens/devices.webp" alt="The hub's Devices page: a MacBook Air, iPhones, iPads, watches, TVs and a Vision Pro in one list" width="100%">

Run x86Sim, or type `x86sim open`, and its window opens. The same page works in any browser at
`http://127.0.0.1:7380`.

| Page | What it is for |
|---|---|
| **Devices** | Every device, running or not. Start, stop, open, copy, rename, erase, add |
| **Develop** | The tools that build apps ([Building apps](BUILDING-APPS.md)) |
| **Versions** | The systems on this computer and those Apple offers |
| **Pre-translate** | Work done ahead of time so devices start faster. It looks after itself |
| **Share** | Links for other people and other computers ([Sharing](SHARING.md)) |
| **Setup** | Checks your computer, and installs what is missing |
| **Settings** | Appearance, updates, limits, your Apple Account |

A device's page has its live screen, its buttons beside it, and its tools on the right: logs, network, accessibility,
Web Inspector, performance, location and more. **Detach window** gives the screen a window of its own.

Closing the window leaves your devices running. **Stop** ends a device, and `x86sim serve stop` ends the hub.

## Touch, mouse and keyboard

| To | Do this |
|---|---|
| Tap, swipe, drag | Click and drag |
| Scroll | Turn the wheel |
| Pinch, rotate | Hold Alt and drag. On a touchscreen, use two fingers |
| Go home, open Control Center | Swipe from the edge, as on a device, or use the buttons beside the screen |
| Type | Click the screen, then type |
| Paste from Linux | Ctrl+V |
| Press Command | Ctrl |
| Home, Lock, volume | F1 to F4 |

- **iPad**: `x86sim pointer` gives it a mouse pointer.
- **Apple TV**: a Siri Remote is on screen. The arrow keys, Return and Escape work too.
- **Apple Watch**: the wheel turns the Digital Crown.
- **Apple Vision Pro**: the mouse looks and pinches.
- **Mac**: an ordinary mouse, with macOS's own cursors. The left Ctrl is Command, the right Ctrl is Control.

## Apps

Drop an app on a device, or:

```sh
x86sim install MyApp.app          # a simulator build
x86sim install MyApp.ipa          # or a device build: .ipa, .xcarchive, or a web address
x86sim launch com.example.myapp
x86sim terminate com.example.myapp
x86sim listapps
x86sim uninstall com.example.myapp
```

Device builds are converted on the way in; the file you give stays as it is. Apps downloaded from the App Store can't
be installed: Apple encrypts them for the device they were bought on, and x86Sim doesn't remove that.

`x86sim launch --console` shows what an app prints. [Debugging](DEBUGGING.md) has logs, crash reports and more.

## Screenshots, video and sound

```sh
x86sim screenshot shot.png
x86sim record start demo.mp4      # ... use the device ...
x86sim record stop
x86sim audio record --secs 5 sound.wav
```

A recording has every frame the device showed, at the time it showed it, and tells you if any was lost. For clean
store screenshots, set the status bar first:

```sh
x86sim status_bar override --time 9:41 --batteryLevel 100 --batteryState charged --cellularBars 4 --wifiBars 3
```

Sound plays in the hub once you turn it on. To hear devices without the hub, set `X86SIM_AUDIO=1`
([Sound](reference/USAGE.md#sound)).

## Set the scene

```sh
x86sim ui appearance dark                       # also content_size, increase_contrast, reduce_motion
x86sim locale --language fr-CA --locale fr_CA
x86sim timezone Europe/Paris
x86sim location set 48.8584,2.2945              # also routes at a speed, and Apple's scenarios
x86sim push com.example.myapp payload.json      # a push notification
x86sim privacy grant photos com.example.myapp   # answer a permission ahead of time
x86sim addmedia photo.jpg clip.mov              # into Photos
x86sim openurl https://example.com
x86sim biometric match --wait 5                 # Face ID says yes
x86sim memwarn                                  # a memory warning
```

`x86sim env` sets many of these at once, from a file if you like: [Testing](TESTING.md#start-from-a-known-device).

**Slow motion.** `x86sim clock 0.5` runs a simulated device at half speed: animations, timers and scrolling together,
so a recording shows every frame. Turn it on first with `x86sim aot features set clock on` and a restart.

## Hardware the simulator lacks

Apple's Simulator has no camera, no motion sensors, no Bluetooth and no NFC. x86Sim can give your app virtual ones, in
iOS simulators. Each is off until you use it, and starts with the device's next start.

| Your app needs | Try |
|---|---|
| A camera | `x86sim camera set photo.jpg` (or a video), or `x86sim camera webcam` |
| Motion sensors | `x86sim motion set landscapeleft`, or play a recording |
| Bluetooth LE | `x86sim bluetooth add heart.json` |
| An NFC tag | `x86sim nfc tap tag.json` |
| Haptics | `x86sim haptics on`, then `x86sim haptics log` |
| ARKit tracking | `x86sim arkit on`, moved by `x86sim motion` |
| Background tasks | `x86sim bgtask com.example.app com.example.app.refresh` |

The file formats and the limits of each are in the [reference](reference/USAGE.md#bluetooth).

## Folding, watches and TVs

<img src="screens/duo.webp" alt="The dual-screen iPhone Duo half open in 3D, with its hinge controls beside it" width="100%">

- **iPhone Duo.** Open and close it with the hinge slider; both screens are live. With Apple's 3D model, from your own
  copy of Xcode, it turns in 3D.
- **Paired watch.** Pair a watch with an iPhone from either device's page, and they start, stop and show side by side.
- **Apple TV.** The "at 1080p" models draw a quarter of the pixels, which helps on a slow GPU.

## Copies, saved devices and starting over

```sh
x86sim erase work                       # as new
x86sim clone work work2                 # a copy
x86sim saved save work logged-in        # keep this state under a name
x86sim saved restore logged-in work3    # a new device that starts there
```

Copies are instant and share their disk space on btrfs and XFS. To keep several devices ready for tests or agents, use
a [pool](LIMITS.md#device-pools).

## Graphics

Devices draw on your GPU when it has a Vulkan driver. With more than one, choose per device:

```sh
x86sim gpu                              # the choices, and the one in use
x86sim gpu work set amd                 # a GPU by name, or auto, or cpu; from the next start
```

## The command line

`x86sim` follows Apple's `xcrun simctl` wherever both have a command, so scripts move over with few changes.
[Getting started](GETTING-STARTED.md#a-command-for-your-terminal) sets it up.

```sh
x86sim help                             # every command
x86sim install --help                   # one command
x86sim --phone work screenshot a.png    # choose the device; without it, the one that is running
x86sim device list
x86sim device create --model "iPhone 17 Pro" work
x86sim start work
x86sim stop work
x86sim runtime list all                 # simulator systems Apple offers
x86sim firmware list                    # device firmware (macOS, iOS, ...)
x86sim update                           # update x86Sim
```

Most commands take `--json` for scripts ([layouts](JSON.md)).

**More:** the [hub and command line reference](reference/USAGE.md) has every option.
