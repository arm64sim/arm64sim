# x86Sim documentation

New here? Start with [Getting started](GETTING-STARTED.md): from the download to your first iPhone and your first Mac.

## Guides

| | |
|---|---|
| [Getting started](GETTING-STARTED.md) | Install x86Sim, start an iPhone, start a Mac. Windows (WSL 2), NixOS and containers. When something doesn't work |
| [Using x86Sim](USAGE.md) | The hub, your keyboard and mouse, installing apps, screenshots and video, location, notifications, the command line |
| [Real macOS and iOS](RETAIL.md) | Run Apple's device firmware: a MacBook Air, an iPhone, an iPad, a Watch, an Apple TV and HomeView |
| [Building apps](BUILDING-APPS.md) | Swift, React Native, Flutter, Kotlin, .NET, Rust, Unity, Xcode projects and more, built on Linux |
| [Testing](TESTING.md) | XCTest and XCUITest, accessibility audits, screen comparison, saved devices |
| [Debugging](DEBUGGING.md) | Logs and crash reports, LLDB, the CPU profiler, network capture, Web Inspector |
| [For AI agents](AGENT-TOOLS.md) | Connect Claude, Codex, Cursor or any MCP client, and let it use a device |
| [Sharing a device](SHARING.md) | Send someone a link to a live device, to watch or to use |
| [Running in CI](CI.md) | GitHub Actions, GitLab CI and your own runners |
| [Many devices on one computer](LIMITS.md) | Memory and CPU limits, device pools, the queue |
| [Compared with Apple's Simulator](PARITY.md) | What is the same, what is better, what is missing |

## Reference

Every option, every number and how each part works. The guides link here where you may want more.

| | |
|---|---|
| [Hub and command line](reference/USAGE.md) | Every page of the hub, device features, pools, serving, containers |
| [Retail devices](reference/RETAIL.md) | How Apple's firmware runs, measurements, and [which command works on which device](reference/RETAIL.md#parity) |
| [The app toolchain](reference/BUILDING-APPS.md) | Each kind of project, signing, devices, publishing, the Apple Account |
| [Tests](reference/TESTING.md) | Test plans, shards, result bundles, Appium, differences from Xcode |
| [Debugging tools](reference/DEBUGGING.md) | LLDB, the profiler, translator settings, Web Inspector, logs |
| [Agent tools](reference/AGENT-TOOLS.md) | Snapshots, targets, flows, OCR, MCP over HTTP, the full tool list |
| [Limits](reference/LIMITS.md) | Every limit, zram, KSM, holders and the queue |
| [JSON output](JSON.md) | The layout of every `--json` answer, with schemas |
| [Building without Xcode.xip](NO-XCODE.md) | Apps for a real iPhone without Apple's SDK download |

## Working on x86Sim

| | |
|---|---|
| [Developing x86Sim](DEVELOPMENT.md) | Build it from source, find your way around, test your change |
| [Architecture](ARCHITECTURE.md) | How it works, part by part |
| [Metal on Vulkan](METAL.md) | How Apple's graphics reach your GPU |
| [Repositories](REPOS.md) · [Linux build](LINUX-BUILD.md) · [Releases](RELEASE.md) | The forks x86Sim uses, what is built where, how a release is made |
| [Workarounds](WORKAROUNDS.md) | Every stand-in in the code, and the proper fix for each |
| [Protocols](protocols) | The wire formats between the host and a device |
