# Testing

Run your XCTest and XCUITest suites, check your screens, and start every run from the same place.

- [Run your tests](#run-your-tests)
- [Faster, and on several devices](#faster-and-on-several-devices)
- [When a test fails](#when-a-test-fails)
- [Accessibility](#accessibility)
- [Start from a known device](#start-from-a-known-device)
- [Compare screens](#compare-screens)
- [Tests without code](#tests-without-code)
- [Differences from Xcode](#differences-from-xcode)

XCTest and XCUITest run on simulators. Everything else on this page works on a [retail iPhone or iPad](RETAIL.md) too.

## Run your tests

With a project on this computer:

```sh
x86sim test work --spm MyPackage                    # a Swift package
xcodebuild test -scheme MyApp \
  -destination 'platform=iOS Simulator,name=work'   # an Xcode project, with x86Sim's xcodebuild
```

With tests that are built already, here or on a Mac:

```sh
x86sim test work --xctestrun MyApp.xctestrun
x86sim test work --app MyApp.app                                       # unit tests inside the app
x86sim test work --ui-test-runner MyAppUITests-Runner.app --app MyApp.app
```

XCTest comes from your copy of Xcode: [set it up once](BUILDING-APPS.md#set-up).

**Only some tests:** `--only-testing MyAppTests/LoginTests/testBadPassword`, or `--skip-testing`.

**What you get:** the log as it runs, a summary with file and line for each failure, `results.json` and `junit.xml`.
Add `--result-bundle R.xcresult` for the result bundle Xcode and its tools read, and `--coverage` for code coverage.
The command exits with 0 when everything passed.

Test plans, retries, time limits, performance baselines, Swift Testing and Appium all work. See the
[reference](reference/TESTING.md#tests-xctest-xcuitest).

## Faster, and on several devices

```sh
x86sim test work --xctestrun F.xctestrun --parallel-testing       # on copies of the device, as Xcode does
x86sim test work --xctestrun F.xctestrun --also-on "iPad Pro"     # the same tests on two devices at once
x86sim test --xctestrun F.xctestrun --shards 3                    # one run spread over a pool of three
```

`--shards` uses devices that are already running, so nothing has to start first:
[device pools](LIMITS.md#device-pools).

## When a test fails

A failed UI test keeps a screen recording. `--no-screen-recording` keeps a screenshot instead, and runs lighter.

### Captures

Add `--capture-on-failure DIR` to keep everything about each failure: the screen, the last seconds of video, the screen
as text, the app's log and the state of the device, with a web page that lists them all.

For something you found by hand:

```sh
x86sim capture work --app com.example.myapp --label "login hangs" --out bug-123
```

[What is in a capture](reference/TESTING.md#captures-on-failure)

## Accessibility

```sh
x86sim ax-audit work                  # check the app in front
x86sim ax-audit work --dynamic-type   # and at the largest text size
```

The audit finds missing labels, touch targets that are too small, weak contrast, text that is cut off, and controls
VoiceOver can't reach. Each finding comes with a fix.

In the hub, open **Accessibility** on a device's page. **Inspect** shows what VoiceOver sees in any element you click,
and **Run audit** marks the problems on the screen.

## Start from a known device

`x86sim env` sets up a device in one go:

```sh
x86sim env work --appearance dark --content-size large --language fr-CA --locale fr_CA \
  --status-bar time=9:41,batteryLevel=100 --location 48.8584,2.2945 --grant photos=com.example.myapp
x86sim env work --file test-env.toml --restart    # the same, from a file
```

**Saved devices** skip the setup altogether. Log in once, save the device, and start each run from there:

```sh
x86sim stop work
x86sim saved save work logged-in
x86sim test --from-saved logged-in --xctestrun F.xctestrun    # a fresh copy for this run, deleted after
```

## Compare screens

```sh
x86sim compare work baselines/home.png --record-missing       # the first time: save the baseline
x86sim compare work baselines/home.png --diff home-diff.png   # later: pass or fail, with a picture of what changed
```

Set a tolerance with `--threshold 0.1%`, and leave out what always changes with `--mask-element "Last updated"`.

## Tests without code

A **flow** is a short file of steps. Record one by using the device, then run it any time:

```sh
x86sim --phone work flow record start --app com.example.myapp
# ... use the app ...
x86sim --phone work flow record stop login
x86sim --phone work flow run login --junit report.xml
```

```toml
[setup]
app = "com.apple.Preferences"

[[steps]]
tap = "General"
[[steps]]
expect = { target = "About", timeout = 5 }
```

When a long flow fails, `flow shrink` finds the shortest one that still does.
[Everything a flow can do](reference/AGENT-TOOLS.md#flows)

## Differences from Xcode

Results match Xcode's on x86Sim's test projects, on iPhone, iPad, Apple TV, Apple Watch and Vision Pro. What still differs
is in the timing and in details of the output, and is
[listed in full](reference/TESTING.md#differences-from-xcode). StoreKit configuration files are not supported yet: tests
that use one run without it.

**In CI:** [Running in CI](CI.md). **More:** the [test reference](reference/TESTING.md).
