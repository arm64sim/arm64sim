# Many devices on one computer

How many devices fit, how to keep them from slowing down your desktop, and how to share them between agents, tests and
people.

- [How many fit?](#how-many-fit)
- [Set limits](#set-limits)
- [Pause a device](#pause-a-device)
- [Device pools](#device-pools)
- [Holders and the queue](#holders-and-the-queue)
- [Fit more](#fit-more)

## How many fit?

```sh
x86sim limits        # what runs, what is free, and whether another would start now
```

Before every start, x86Sim checks that there is enough free memory and that the computer isn't overloaded. If not, it
says so instead of slowing everything down. A simulator needs about 2.5 to 3 GB, a
retail iPhone about 5.5 GB (16 to 19 GB the first time it starts).

## Set limits

In the hub: **Settings** › **Limits**, and **Limits** on a device's page. In a terminal:

```sh
x86sim limits set X86SIM_MAX_DEVICES=3 X86SIM_MIN_FREE_MEM=5G    # for the computer
x86sim limits device work mem_max=6G cpu_quota=400%              # for one device: 6 GB, four cores
```

By default a start needs 3 GB of free memory, a device may use at most 12 GB, and your desktop programs come first when
the CPU is busy. [Every setting](reference/LIMITS.md#host-wide-limits)

### UI tests

While a UI test runs, a device's disk limit is lifted so apps start in time.
[Why](reference/LIMITS.md#ui-tests)

## Pause a device

```sh
x86sim pause work
x86sim resume work
```

A paused device uses no CPU. After a minute most of its memory is given back too, if your computer has compressed swap
([zram](#fit-more)). It resumes at once.

## Device pools

A pool keeps devices started and ready. Whoever needs one takes it, uses it and gives it back, and it is reset for the
next:

```sh
x86sim pool up 3 --model "iPhone 17 Pro"              # three devices, ready
phone=$(x86sim pool take --ttl 900 --hold-parent)     # take one, for at most 15 minutes
x86sim install "$phone" MyApp.ipa
x86sim pool release "$phone"                          # give it back
x86sim pool status
x86sim pool down --delete
```

- **Free devices cost no CPU.** They are frozen until someone takes one.
- **Forgotten devices come back.** A lease ends after its time, or when the program that took it ends.
- **Resets** remove the apps that were installed. `--reset erase` starts from scratch, `--reset none` leaves everything.
- **Start from your own state:** `x86sim pool up 3 --from logged-in` copies a
  [saved device](TESTING.md#start-from-a-known-device).
- **Lighter devices:** `--preset lean` turns off parts of iOS most tests never touch, such as Siri and widgets.

[Everything about pools](reference/USAGE.md#device-pool)

## Holders and the queue

When there is no room, a start or a take can wait its turn:

```sh
x86sim start work --wait 600
x86sim pool take --wait 600
```

The queue is fair: whoever holds the fewest devices goes first. Someone who won't need their device for a while can
**park** it (`x86sim limits park work`, or in the hub). It stays as it is, and is given up only if somebody is waiting.
Nothing else is ever taken from its holder. The hub's Devices page shows who holds what and who is waiting.
[The rules in full](reference/LIMITS.md#holders-and-the-queue)

## Fit more

Two settings of Linux let more devices fit. x86Sim never changes them itself, because they need root:

- **zram**, swap in compressed memory. Device memory shrinks to about a quarter. Fedora has it already.
  [Set it up](reference/LIMITS.md#many-devices-on-one-host)
- **KSM**, which lets simulators share memory that is the same in each: `x86sim pool ksm on`.

If you run several devices, also raise the number of file watches Linux allows. `x86sim check` tells you when it is too
low, and [here is how](reference/LIMITS.md#many-devices-on-one-host).

**More:** the [limits reference](reference/LIMITS.md).
