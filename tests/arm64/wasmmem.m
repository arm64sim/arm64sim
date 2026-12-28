// WebKit takes its RAM size from memorystatus_control(GET_MEMLIMIT_PROPERTIES). An answer of 0 with nothing written made
// it whatever lay on the stack: at 0 every WebAssembly.Memory threw "Out of memory" (#1012). As on a Mac it fails (EPERM).
//   clang -target arm64-apple-ios17.0-simulator -isysroot sdks/iPhoneSimulator.sdk -fuse-ld=lld -fobjc-arc -framework Foundation -framework JavaScriptCore -o wasmmem.sim wasmmem.m
#import <JavaScriptCore/JavaScriptCore.h>
#include <errno.h>
int memorystatus_control(uint32_t command, int32_t pid, uint32_t flags, void* buffer, size_t size);
int main(void)
{
	int32_t limit[4];
	int r = memorystatus_control(8, getpid(), 0, limit, sizeof limit), e = errno;
	NSString* js = @"[{initial: 1}, {initial: 256}, {initial: 256, maximum: 32768}].map(d => { try { new WebAssembly.Memory(d); return 'ok' } catch (e) { return '' + e } }).join()";
	NSString* got = [[[JSContext new] evaluateScript:js] toString];
	printf("limit: %d (errno %d), memories: %s\n", r, e, got.UTF8String);
	return r == -1 && e == EPERM && [got isEqual:@"ok,ok,ok"] ? 0 : 1;
}
