# Debugging

Find out what your app does, why it crashed, and where its time goes.

- [Logs and crashes](#logs-and-crashes)
- [Breakpoints (LLDB)](#breakpoints-lldb)
- [Network](#network)
- [Web pages and web views](#web-pages-and-web-views)
- [Where the time goes](#where-the-time-goes)
- [Memory](#memory)
- [When x86Sim itself is the problem](#when-x86sim-itself-is-the-problem)

Everything here works in simulators. Logs, LLDB, network capture and Web Inspector also work on a
[retail iPhone or iPad](RETAIL.md).

## Logs and crashes

```sh
x86sim logs com.example.myapp                 # its log, and its last crash report
x86sim logs com.example.myapp --follow        # live
x86sim launch --console com.example.myapp     # start it and see what it prints
x86sim app-state com.example.myapp            # is it running, in front, suspended? how did it end?
```

`x86sim log stream` and `x86sim log show` read a simulator's system log, as on a Mac. In the hub, **Logs** on a device's
page shows, copies and saves the same.

## Breakpoints (LLDB)

```sh
x86sim debug work com.example.myapp            # attach to the running app
x86sim debug work com.example.myapp --launch   # start it stopped, before main
```

This is the LLDB you know: breakpoints, stepping, `bt`, `frame variable`, and `po` with Swift values. It finds your
symbols next to the app, or where `--symbols MyApp.app.dSYM` says. [`x86sim dev setup`](BUILDING-APPS.md#set-up)
installs the Swift version of LLDB.

Watchpoints are not supported. [Limits](reference/DEBUGGING.md#debugging-lldb)

## Network

See every request your app makes, HTTPS included, with no proxy and no certificate to install:

```sh
x86sim net work capture com.example.myapp on --relaunch
x86sim net work log --filter status:5xx
x86sim net work show 12                        # headers, bodies, timings
```

And answer requests yourself, to see how the app copes:

```sh
x86sim net work mock add https://api.example.com/user --status 500
x86sim net work mock add https://api.example.com/feed --fail offline
```

The hub has the same under **Network** on a device's page. It covers `URLSession`, in apps you install.

## Web pages and web views

```sh
x86sim inspect work
```

WebKit's own Web Inspector opens in your browser, on a page in Safari or a web view in your app: elements, console,
network, sources, storage. Your app's web views appear when the app sets `isInspectable = true`, as on a Mac.

## Where the time goes

```sh
x86sim profile work com.example.myapp --secs 10
```

It lists the busiest functions and writes a file for [speedscope.app](https://www.speedscope.app). With `--format gecko`
the file is for the [Firefox Profiler](https://profiler.firefox.com). Simulators only.

Compare functions with each other rather than with a real iPhone: the code runs translated, so some things cost more
here and others less.

## Memory

`x86sim ps --sort pss` shows what each process on a device uses, and `x86sim memwarn` sends a memory warning. There are
no Allocations, Leaks or memory graph tools yet.

## When x86Sim itself is the problem

```sh
x86sim check          # is this computer ready?
x86sim diagnose       # collect logs for a bug report
```

`X86SIM_LOG=debug` in front of a command makes x86Sim say more. The [reference](reference/DEBUGGING.md) covers x86Sim's
own logs, settings of the translator per app, SwiftUI drawing that comes out blank, and an app's own system calls.
