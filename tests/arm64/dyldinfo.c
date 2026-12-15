// tests/arm64/dyldinfo.c (arm64sim): a process's own dyld_all_image_infos lists its main executable first, as the host
// dyld's does on a Mac. Natively that list is Darling's dyld's: it added dyld_sim, dyld_sim added every image it
// loads, and the main executable was in it nowhere, so lldb took dyld for the program (breakpoints in it never
// resolved) and code reading its own process's list through task_info(TASK_DYLD_INFO) (crash reporters) never found
// it. libarm64jit's copy of the list puts it first on x86-64 hosts (host.cpp a64_all_image_infos). Darling's dyld2.cpp
// useSimulatorDyld adds it now, before dyld_sim.
// Checks: task_info(TASK_DYLD_INFO) answers the struct (version 15 or later); infoArray[0] is this executable's mach
// header (_mh_execute_header) and of type MH_EXECUTE, its path is this program's (_NSGetExecutablePath); the
// executable is listed once; dyld_sim is in the list.
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: x86sim --phone NAME spawn
// tests/arm64/dyldinfo.sim (tests/arm64/native.sh runs every probe).
#include <mach-o/dyld.h>
#include <mach-o/dyld_images.h>
#include <mach-o/loader.h>
#include <mach/mach.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

extern const struct mach_header_64 _mh_execute_header;  // the linker's: this program's mach header
int _NSGetExecutablePath(char *buf, uint32_t *bufsize);  // mach-o/dyld.h

static int bad;
#define CHECK(c, ...)                         \
    do {                                      \
        if (c) printf("ok  ");                \
        else { printf("BAD "); bad++; }       \
        printf(__VA_ARGS__);                  \
        printf("\n");                         \
    } while (0)

int main(void) {
    struct task_dyld_info di;
    mach_msg_type_number_t n = TASK_DYLD_INFO_COUNT;
    kern_return_t kr = task_info(mach_task_self(), TASK_DYLD_INFO, (task_info_t)&di, &n);
    CHECK(kr == KERN_SUCCESS && di.all_image_info_addr != 0, "task_info(TASK_DYLD_INFO): kr %d, struct at %#llx",
          kr, (unsigned long long)di.all_image_info_addr);
    if (kr != KERN_SUCCESS || di.all_image_info_addr == 0) return bad;
    const struct dyld_all_image_infos *aii = (const struct dyld_all_image_infos *)(uintptr_t)di.all_image_info_addr;
    CHECK(aii->version >= 15 && aii->infoArrayCount > 0 && aii->infoArray != NULL, "version %u, %u images",
          aii->version, aii->infoArrayCount);
    if (aii->infoArray == NULL || aii->infoArrayCount == 0) return bad;

    const struct mach_header *self = (const struct mach_header *)&_mh_execute_header;
    const struct dyld_image_info *first = &aii->infoArray[0];
    CHECK(first->imageLoadAddress == self, "infoArray[0] is the main executable: %p (main %p, %s)",
          (const void *)first->imageLoadAddress, (const void *)self, first->imageFilePath ? first->imageFilePath : "(no path)");
    CHECK(first->imageLoadAddress != NULL && first->imageLoadAddress->filetype == MH_EXECUTE,
          "infoArray[0] is of type MH_EXECUTE (%u)", first->imageLoadAddress ? first->imageLoadAddress->filetype : 0);
    const char *path = first->imageFilePath ? first->imageFilePath : "";
    char exe[1024];
    uint32_t len = sizeof(exe);
    const char *name = _NSGetExecutablePath(exe, &len) == 0 ? strrchr(exe, '/') : NULL;
    CHECK(name != NULL && strlen(path) >= strlen(name) && strcmp(path + strlen(path) - strlen(name), name) == 0,
          "infoArray[0]'s path ends as the program's (%s)", name ? name : "?");

    unsigned mains = 0, sims = 0;
    for (uint32_t i = 0; i < aii->infoArrayCount; i++) {
        const struct dyld_image_info *e = &aii->infoArray[i];
        if (e->imageLoadAddress == self) mains++;
        if (e->imageLoadAddress != NULL && e->imageLoadAddress->filetype == MH_DYLINKER) sims++;
    }
    CHECK(mains == 1, "the main executable is listed once (%u)", mains);
    CHECK(sims >= 1, "dyld_sim is listed (%u images of type MH_DYLINKER)", sims);
    return bad;
}
