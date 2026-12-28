# Building apps

Write an app on Linux, build it, and run it on a device a moment later. x86Sim brings the tools: Swift, Apple's own
build engine, and Linux versions of the Xcode tools a build calls.

- [Set up](#set-up)
- [A new app](#a-new-app)
- [Your own project](#your-own-project)
- [The daily loop](#the-daily-loop)
- [Xcode projects and scripts](#xcode-projects-and-scripts)
- [Mac apps](#mac-apps)
- [Real devices and publishing](#real-devices-and-publishing)
- [When a build fails](#when-a-build-fails)

## Set up

Open the hub's **Develop** page and follow it, or:

```sh
x86sim dev setup                                    # the tools, in your home folder; no root
x86sim dev setup sdk --xip ~/Downloads/Xcode.xip    # Apple's SDK, from your copy of Xcode
x86sim dev status                                   # what is ready, and what is missing
```

Apple's SDK comes from Xcode, which you download from [developer.apple.com](https://developer.apple.com/download/all/)
with a free Apple ID. x86Sim can fetch it for you: choose **Download Xcode** on the Develop page. The SDK also carries
XCTest, so tests need it too. (No Xcode download? There is [another way](NO-XCODE.md), with limits.)

Some projects need one more piece:

| For | Run |
|---|---|
| Xcode projects, Capacitor, Cordova, NativeScript, Godot, Unity | `x86sim dev setup swiftbuild` |
| Metal shaders (`.metal` files) | `x86sim dev setup metal` |
| .NET for iOS and MAUI | `x86sim dev setup dotnet` |
| Flutter on a real iPhone | `x86sim dev setup flutter` |
| Tuist, XcodeGen, Carthage | `x86sim dev setup tuist`, `xcodegen` or `carthage` |

## A new app

```sh
x86sim dev new HelloApp
x86sim dev run HelloApp
```

That is a SwiftUI app, running on your device. The same project builds for iOS, tvOS, watchOS and visionOS.

## Your own project

Point x86Sim at the folder. It sees what kind of project it is, installs its packages and builds it:

```sh
x86sim dev run path/to/project --phone work
```

| You use | Works |
|---|---|
| **Swift, SwiftUI, Objective-C, C, C++** | Swift packages, Xcode projects and workspaces, CocoaPods, Carthage, Tuist, XcodeGen |
| **React Native, Expo** | with Metro and Fast Refresh, on iPhone and iPad |
| **Flutter** | with hot reload, on iPhone and iPad |
| **Kotlin Multiplatform** | with Compose Multiplatform |
| **.NET** | .NET for iOS and MAUI |
| **Rust** | Tauri 2, Dioxus, Bevy, or UIKit through objc2 |
| **Web apps** | Capacitor, Ionic, Cordova, NativeScript |
| **Games** | Godot 4; Unity, with its Linux editor and a license |

Not yet: Bazel's `rules_apple`, and Unreal Engine, which builds iOS only on a Mac.

[What a project can be](reference/BUILDING-APPS.md#what-a-project-can-be) says how each is recognised and built.

## The daily loop

```sh
x86sim dev run            # build, install, launch
x86sim dev build          # only build; prints where the .app is
x86sim dev reload         # React Native: load the JavaScript again
x86sim dev test --xctest  # a Swift package's tests, on the device
```

**Flutter hot reload.** `x86sim dev flutter devices` adds your devices to Flutter once. After that, `flutter run -d work`
is what it is on a Mac: `r` reloads, and DevTools and your editor's breakpoints work.

**Expo and React Native.** `x86sim dev run` starts Metro, and your edits show up as you save.

## Xcode projects and scripts

x86Sim builds Xcode projects with [Swift Build](https://github.com/swiftlang/swift-build), the engine inside Xcode. It
handles app extensions, widgets, watch apps, App Clips, Swift packages, storyboards, asset catalogs, Core ML models and
App Intents.

Scripts that call Xcode's tools keep working. Put x86Sim's versions first on your `PATH`:

```sh
export PATH=~/.local/share/x86sim-dev/bin:$PATH
xcodebuild -scheme MyApp -destination 'platform=iOS Simulator,name=work' test
```

`xcodebuild`, `xcrun`, `xcode-select` and `fastlane` are there.

**One difference to know:** a Mac's disk ignores upper and lower case in file names, and Linux's doesn't. A file
imported under the wrong case is not found here.

## Mac apps

```sh
x86sim dev ship-mac MyMacApp
```

This builds and signs a Swift package as a macOS `.app` and a `.zip`. To try Mac apps on Linux, there is
[a real macOS](RETAIL.md).

## Real devices and publishing

> [!WARNING]
> Apple's agreement allows its SDKs only on Apple-branded computers. An app signed or uploaded from a Linux PC is built
> outside those terms, which could put your Apple Developer Program membership at risk. **The completely safe way is to
> build your releases on Apple hardware**, such as a macOS CI service (Xcode Cloud, GitHub Actions macOS runners,
> Codemagic, Bitrise), and to use x86Sim to develop and test. The publishing commands say this and ask before they go
> on. *This is not legal advice.*

**On your own iPhone,** over USB, with a free Apple ID:

```sh
x86sim dev auth                       # sign in once
x86sim dev device                     # build, sign, install, launch
x86sim dev device --lldb              # and debug it
x86sim dev device --console 20        # and show what it prints
```

It works over Tailscale too, with no cable.

**TestFlight and the App Store** need a paid developer account and an App Store Connect API key:

```sh
x86sim dev ship                       # build, sign and check the .ipa
x86sim dev ship --upload              # and send it to TestFlight
```

Every option is in the [reference](reference/BUILDING-APPS.md#real-devices-and-publishing), together with the
[Apple Account](reference/BUILDING-APPS.md#apple-account): what is stored (never your password) and how to sign out.

## When a build fails

1. Run `x86sim dev status`. It names what is missing, with the command that installs it.
2. After an update of x86Sim, run `x86sim dev setup repair`.
3. **"setting up uid map: Permission denied"** on Ubuntu, or **"Too many open files"**: `x86sim dev status` shows the
   fix.
4. **Asset catalogs with SVG, PDF or HEIC images** need three small programs from your distribution. Setup's
   **Install** adds them.
5. **xtool asks for a newer libimobiledevice** on Ubuntu 24.04:
   [how to build it](reference/BUILDING-APPS.md#apple-account).

**More:** the [app toolchain reference](reference/BUILDING-APPS.md).
