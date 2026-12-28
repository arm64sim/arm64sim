// x86Sim: which attachments each IOSurface has, as iosurfaced publishes it (host/iosurfaced writes, libsimshim's
// simshim_iosurface.c reads): a file every simulator process can map, one 64-bit entry a surface, at id % IOSURF_KEYS_N.
//   bits 48-63   id / IOSURF_KEYS_N + 1: the surface the entry is of (two can share it; the last one written has it)
//   bits 0-47    one a key, its hash % 48: set while the surface has a value under a key with that hash
// So a clear bit under the surface's own tag says that it has no value under the key; a set one can be another key's.
// The + 1 keeps a surface without any value apart from an entry nobody has written (0).
#ifndef X86SIM_IOSURFKEYS_H
#define X86SIM_IOSURFKEYS_H
#include <CoreFoundation/CoreFoundation.h>
#include <stdint.h>

#define IOSURF_KEYS_PATH "/private/tmp/x86sim-iosurface-keys"
#define IOSURF_KEYS_N 65536

static inline uint64_t iosurf_keys_tag(uint32_t id) { return (uint64_t)(id / IOSURF_KEYS_N + 1) << 48; }
// the key's bit (FNV-1a over its UTF-8: both sides must agree, which CFHash does not promise across processes);
// all of them for a key that is no string or a long one, which therefore never reads as absent
static inline uint64_t iosurf_key_bit(CFTypeRef key) {
	char b[128];
	if (CFGetTypeID(key) != CFStringGetTypeID() || !CFStringGetCString((CFStringRef)key, b, sizeof b, kCFStringEncodingUTF8))
		return (1ull << 48) - 1;
	uint32_t h = 2166136261u;
	for (const char* c = b; *c; c++) h = (h ^ (uint8_t)*c) * 16777619u;
	return 1ull << (h % 48);
}
#endif
