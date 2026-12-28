// x86Sim: apsd without a Mac to answer for it stays off Apple's push server.
//
// A simulator's apsd has no identity of its own: it signs in to the APNs sandbox with the certificate of the Mac it runs
// on, which CoreSimulatorService lends it (com.apple.CoreSimulator.SimIdentityService: get_identity, raw_sign). Only
// Apple's hardware has such a certificate, so x86Sim cannot serve that. apsd asks for it after it has connected, and
// takes a refusal for a closed connection, not for a failure: it connected again at once, without a delay, about twice
// a second for as long as the device ran (18 % of a core on an idle iPhone, as much on its watch; only paired devices
// run apsd).
//
// apsd knows hosts that cannot do this: below macOS 13 (kern.osrelease 22) +[APSSimulatorSupport isBuildSupported] is NO
// and it opens no connection; its clients are served as before, without a token. x86Sim is such a host, whatever macOS
// version it shows to everything else (docs/WORKAROUNDS.md).
#include "simshim_log.h"
#include <objc/runtime.h>
#include <stdbool.h>
#include <string.h>

static bool shim_aps_unsupported(id self, SEL sel) { return false; }

__attribute__((constructor)) static void shim_aps_init(void)
{
	if (strcmp(getprogname(), "apsd"))
		return;
	Method m = class_getClassMethod(objc_getClass("APSSimulatorSupport"), sel_registerName("isBuildSupported"));
	if (m)
		method_setImplementation(m, (IMP) shim_aps_unsupported);
	else
		shim_log("simshim: apsd: no isBuildSupported\n", 35);
}
