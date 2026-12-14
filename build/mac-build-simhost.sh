#!/bin/sh
# Build host/simhost/simhost (macOS, runs inside Darling) on Linux (build/mac-env.sh): universal, x86_64 for an x86-64
# host's Darling and arm64 for an arm64 host's (arm64sim)
. "$(dirname "$0")/mac-env.sh"
cd "$X/host/simhost"
mac 'mkdir -p /tmp/simhost && cat > /tmp/simhost/simhost.c && cd /tmp/simhost &&
	xcrun clang -arch x86_64 -mmacosx-version-min=10.15 -O1 -Wall -o simhost.x86_64 simhost.c >&2 &&
	xcrun clang -arch arm64 -mmacosx-version-min=11.0 -O1 -Wall -o simhost.arm64 simhost.c >&2 &&
	xcrun lipo -create -output simhost simhost.x86_64 simhost.arm64 >&2 && cat simhost' < simhost.c > simhost.new &&
	[ -s simhost.new ] && mv simhost.new simhost && chmod +x simhost
