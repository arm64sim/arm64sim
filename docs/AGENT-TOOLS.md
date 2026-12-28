# For AI agents

x86Sim gives a coding agent what a human tester has: a device to run the app on, eyes to read the screen, and hands to
use it. It works with Claude Code, Codex, Cursor and anything else that speaks
[MCP](https://modelcontextprotocol.io), or with a plain shell.

<img src="screens/agent.webp" alt="An agent's view of an iPhone: the screen as a list of elements with references, beside the screen itself" width="100%">

- [Connect your agent](#connect-your-agent)
- [How it works](#how-it-works)
- [What an agent can do](#what-an-agent-can-do)
- [Several agents at once](#several-agents-at-once)
- [From another machine](#from-another-machine)
- [What your agent can't do](#what-your-agent-cant-do)

## Connect your agent

**Claude Code:**

```sh
claude mcp add x86sim -- ~/.local/share/x86sim/x86sim.AppImage mcp
```

**Any other MCP client** takes the same command in its settings:

```json
{ "mcpServers": { "x86sim": { "command": "/home/you/.local/share/x86sim/x86sim.AppImage", "args": ["mcp"] } } }
```

**An agent that works in a shell** needs no server: every tool is also an `x86sim` command. Give it the
[skill file](../skills/x86sim/SKILL.md), which teaches it the loop:

```sh
x86sim skill install
```

Then ask for what you want: *"Run the app on an iPhone, sign in with the test account and tell me what's wrong with the
settings screen."*

## How it works

**The screen is text.** One call lists everything on the screen, each with a reference:

```
device work · 402x874 pt · front com.apple.Preferences
@e17 button "General" id=com.apple.settings.general (201,319)
@e18 button "Accessibility" id=com.apple.settings.accessibility (201,371)
@e28 searchfield "Search" (201,822)
```

**Actions use the references, and answer with the next screen:**

```sh
x86sim --phone work tap @e17
x86sim --phone work fill Email=me@example.com Password=secret --submit-tap "Sign In"
x86sim --phone work expect "Welcome" --timeout 5
```

So an agent rarely needs a screenshot, which saves time and tokens. An element keeps its reference while it stays on
screen, and an action waits until the screen is still, so there is nothing to time by hand.

**When the screen is only pixels,** as in a game, x86Sim reads the text in the picture. And a screenshot can mark every
element with its reference, for agents that prefer to look.

### First snapshot

The first look at a freshly started device takes about a second, because iOS turns its accessibility on. After that it
takes milliseconds. [Details](reference/AGENT-TOOLS.md#agents-reading-the-screen-and-acting-on-it)

## What an agent can do

More than 120 tools, in these groups:

| | |
|---|---|
| **Look and act** | Read the screen, tap, type, fill forms, scroll, wait for something, check something |
| **Apps** | Install, launch, stop, read logs and crash reports |
| **Build and test** | Build a project, run it, run XCTest suites |
| **Debug** | LLDB, the CPU profiler, network capture and mock answers, web pages |
| **Accessibility** | Inspect elements, audit a screen |
| **The device** | Location, notifications, permissions, dark mode, language, Face ID, rotation, the iPhone Duo's hinge |
| **Record** | Screenshots, video, sound, comparison with a baseline |
| **Devices** | Create, start, copy, save, take one from a pool, share one with you |

Everything works on simulators. A [retail iPhone or iPad](RETAIL.md) has nearly all of it. A retail Mac is driven by
screenshot, mouse and keyboard, and so are the retail Watch, TV and HomeView with their own controls.

[Every tool, by group](reference/AGENT-TOOLS.md#from-another-machine-mcp-over-http)

### Flows

An agent can record what it did as a flow, a file of steps that runs again without the agent.
[Testing](TESTING.md#tests-without-code) shows one.

## Several agents at once

Give them a pool. Each agent takes a device, uses it and hands it back clean. When all are taken, the next one waits
its turn:

```sh
x86sim pool up 3 --model "iPhone 17 Pro"
```

Free devices are frozen and use no CPU. When an agent's session ends, its device goes back by itself.
[Device pools](LIMITS.md#device-pools)

**Watch it work.** Open the agent's device in the hub. You can take over at any time.

## From another machine

`x86sim serve` answers the same tools over HTTPS, so an agent elsewhere can use the devices on your computer:

```sh
x86sim serve --bg --tailscale
x86sim serve link --agent --devices --ttl 1d    # prints the address, a token and the command to add it
```

`--devices` limits the agent to devices and apps. Without it, the agent can also build, read and write files on your
computer as you, so give that only to an agent you trust.

claude.ai and ChatGPT can connect too: add `https://<your address>/mcp` as a connector, and approve it in the hub. They
need a public address (`--funnel` or `--cloudflared`).
[MCP over HTTP](reference/AGENT-TOOLS.md#from-another-machine-mcp-over-http)

## What your agent can't do

- **Use your Apple Account.** No tool signs in, and none reads your credentials.
- **Publish by surprise.** A build for the App Store is refused until you have accepted the risk that Apple's terms
  bring.

**More:** the [agent tools reference](reference/AGENT-TOOLS.md).
