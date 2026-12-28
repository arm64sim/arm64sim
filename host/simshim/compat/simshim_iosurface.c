// x86Sim: the two requests backboardd made to iosurfaced for every frame it composited, answered in the process.
//
// On a device IOSurface's calls are cheap kernel traps; in the simulator each is an XPC round trip to
// com.apple.IOSurface.Remote (here host/iosurfaced, through darlingserver both ways). For every frame CoreAnimation
// makes two that change nothing: CAShmemImageQueueCopyImageInfo looks up the surface of an image-queue layer it looked
// up for the last frame, and CA::WindowServer::IOSurface::remove_roi removes an attachment the display's surface does
// not have. Together they were about 2 ms of CPU a frame, 40 % of what backboardd, iosurfaced and darlingserver use for a
// plain animation.
//
// IOSurface is referenced weakly and looked up at run time (-Wl,-U in mac-build-arm64-shims.sh): most processes that
// load libsimshim never load it.
#include "simshim_real.h"
#include "iosurfkeys.h"
#include <IOSurface/IOSurfaceRef.h>
#include <dispatch/dispatch.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

extern IOSurfaceRef IOSurfaceLookup(IOSurfaceID id) __attribute__((weak_import));
extern IOSurfaceID IOSurfaceGetID(IOSurfaceRef s) __attribute__((weak_import));
extern void IOSurfaceRemoveValue(IOSurfaceRef s, CFStringRef key) __attribute__((weak_import));

// backboardd's recent lookups, each held while it is in use and up to 2 s after. An id names the same surface for as
// long as iosurfaced runs (it never gives one out again, and its clients exit when it does), and a surface's memory is
// shared, so a reference made for an earlier frame shows what is in it now. What a new one would have besides is the
// seed as of the lookup, which nothing in QuartzCore reads: layers whose surface the CPU redraws follow it all the same.
#define SHIM_SURFS 16   // surfaces: an image queue rotates 2 or 3, a video's pool can be larger; the rest asks each time
static struct { IOSurfaceID id; bool used; IOSurfaceRef s; } shim_surfs[SHIM_SURFS];
static pthread_mutex_t shim_surfs_lock = PTHREAD_MUTEX_INITIALIZER;
static bool shim_surfs_timer;

// every second while any is held: those nobody looked up since the last time go. A timer, not the next lookup: with
// the screen still there is none, and a closed app's surfaces would stay
static void shim_surfs_sweep(void* ctx)
{
	(void) ctx;
	IOSurfaceRef drop[SHIM_SURFS];
	int n = 0;
	bool more = false;
	pthread_mutex_lock(&shim_surfs_lock);
	for (int i = 0; i < SHIM_SURFS; i++) {
		if (!shim_surfs[i].s)
			continue;
		if (shim_surfs[i].used)
			more = true, shim_surfs[i].used = false;
		else
			drop[n++] = shim_surfs[i].s, shim_surfs[i].s = NULL;
	}
	shim_surfs_timer = more;
	pthread_mutex_unlock(&shim_surfs_lock);
	while (n)
		CFRelease(drop[--n]);
	if (more)
		dispatch_after_f(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_global_queue(0, 0), NULL, shim_surfs_sweep);
}

static IOSurfaceRef shim_IOSurfaceLookup(IOSurfaceID id)
{
	static int compositor = -1;
	if (compositor < 0)
		compositor = !strcmp(getprogname(), "backboardd");
	if (!compositor)
		return SHIM_REAL(IOSurfaceLookup)(id);
	IOSurfaceRef s = NULL;
	int slot = -1;
	pthread_mutex_lock(&shim_surfs_lock);
	for (int i = 0; i < SHIM_SURFS && !s; i++)
		if (shim_surfs[i].s && shim_surfs[i].id == id)
			s = (IOSurfaceRef) CFRetain(shim_surfs[i].s), shim_surfs[i].used = true;
	pthread_mutex_unlock(&shim_surfs_lock);
	if (s || !(s = SHIM_REAL(IOSurfaceLookup)(id)))
		return s;
	bool arm = false;
	pthread_mutex_lock(&shim_surfs_lock);
	for (int i = 0; i < SHIM_SURFS && slot < 0; i++)
		if (!shim_surfs[i].s)
			slot = i;
	if (slot >= 0) {
		shim_surfs[slot].id = id, shim_surfs[slot].used = true, shim_surfs[slot].s = (IOSurfaceRef) CFRetain(s);
		arm = !shim_surfs_timer, shim_surfs_timer = true;
	}
	pthread_mutex_unlock(&shim_surfs_lock);
	if (arm)
		dispatch_after_f(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_global_queue(0, 0), NULL, shim_surfs_sweep);
	return s;
}
DYLD_INTERPOSE(shim_IOSurfaceLookup, IOSurfaceLookup)

// may the surface have a value under this key? iosurfaced says, for every surface, whoever set the value (iosurfkeys.h).
// Without its table the answer is always yes. Also where IOSurface emulates itself in the process (either variable makes
// it, as its __check_needs_emulation reads them; X86SIM_IOSURFACE=0 sets the first): such a process gives its surfaces
// ids of its own, under which the table has other surfaces
static bool shim_surf_may_have(IOSurfaceRef s, CFStringRef key)
{
	static _Atomic uint64_t* table;
	static dispatch_once_t once;
	dispatch_once(&once, ^{
		bool emulated = getenv("IOSURFACE_REMOTE_EMULATED") || getenv("XPC_NULL_BOOTSTRAP");
		int fd = emulated ? -1 : open(IOSURF_KEYS_PATH, O_RDONLY);
		if (fd < 0)
			return;
		void* m = mmap(NULL, IOSURF_KEYS_N * sizeof(uint64_t), PROT_READ, MAP_SHARED, fd, 0);
		close(fd);
		if (m != MAP_FAILED)
			table = m;
	});
	if (!table)
		return true;
	IOSurfaceID id = SHIM_REAL(IOSurfaceGetID)(s);
	uint64_t e = atomic_load(&table[id % IOSURF_KEYS_N]);
	return (e ^ iosurf_keys_tag(id)) >> 48 || (e & iosurf_key_bit(key));
}

static void shim_IOSurfaceRemoveValue(IOSurfaceRef s, CFStringRef key)
{
	if (!s || !key || shim_surf_may_have(s, key))
		SHIM_REAL(IOSurfaceRemoveValue)(s, key);
}
DYLD_INTERPOSE(shim_IOSurfaceRemoveValue, IOSurfaceRemoveValue)
