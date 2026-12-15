// tests/arm64/daccaps.c (arm64sim; x86Sim GitHub issue #297): an app holds no file-permission override. In the
// userns mode (docs/RELEASE.md) the container runs as uid 0 of the holder's user namespace with every capability in
// it, so an app's chmod 000 file or 555 directory never denied it anything (CAP_DAC_OVERRIDE, CAP_DAC_READ_SEARCH,
// CAP_FOWNER), where Apple's simulator runs the app as the Mac's user. Apps (executables under
// /Containers/Bundle/Application/) and the XCTest agent give those up before their first instruction: libarm64jit's
// drop_dac_caps on x86-64, mldr's natively. Other programs keep them (daemons take root paths on uid 0).
// The probe copies itself under $TMPDIR/Containers/Bundle/Application/<id>/ and runs the copy, which checks: its
// effective capabilities have none of the three (Linux capget, "svc #0xffe9" as x86Sim's shims make Linux calls);
// a mode 000 file of its own can't be opened; a mode 555 directory of its own takes no new file. Where the container
// holds none of them (rootless and setuid Darling: the user's own ids) the copy's checks hold anyway: the first line
// says which.
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: x86sim --phone NAME spawn
// tests/arm64/daccaps.sim (tests/arm64/native.sh runs every probe).
#include <errno.h>
#include <fcntl.h>
#include <mach-o/dyld.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

enum { L_CAPGET = 90 };  // arm64 Linux
enum { CAP_DAC_OVERRIDE = 1, CAP_DAC_READ_SEARCH = 2, CAP_FOWNER = 3 };
#define DAC_MASK ((1u << CAP_DAC_OVERRIDE) | (1u << CAP_DAC_READ_SEARCH) | (1u << CAP_FOWNER))

static long lsvc(long n, long a, long b) {
    register long x0 __asm__("x0") = a, x1 __asm__("x1") = b;
    register long x8 __asm__("x8") = n;
    __asm__ volatile("svc #0xffe9" : "+r"(x0) : "r"(x1), "r"(x8) : "memory");
    return x0;
}

// the effective set's low word, or -1
static int64_t effective_caps(void) {
    struct { uint32_t version; int pid; } h = {0x20080522 /* _LINUX_CAPABILITY_VERSION_3 */, 0};
    struct { uint32_t effective, permitted, inheritable; } d[2];
    memset(d, 0, sizeof(d));
    return lsvc(L_CAPGET, (long)&h, (long)d) == 0 ? (int64_t)d[0].effective : -1;
}

static int bad;
#define CHECK(c, ...)                         \
    do {                                      \
        if (c) printf("ok  ");                \
        else { printf("BAD "); bad++; }       \
        printf(__VA_ARGS__);                  \
        printf("\n");                         \
    } while (0)

static int child(const char *dir) {
    const int64_t caps = effective_caps();
    CHECK(caps >= 0 && !(caps & DAC_MASK), "app: effective capabilities %#llx (CAP_DAC_OVERRIDE, CAP_DAC_READ_SEARCH, CAP_FOWNER: none)",
          (long long)caps);
    char f[1024], d[1024], g[1100];
    snprintf(f, sizeof(f), "%s/locked", dir);
    snprintf(d, sizeof(d), "%s/readonly", dir);
    snprintf(g, sizeof(g), "%s/new", d);
    int fd = open(f, O_CREAT | O_WRONLY | O_TRUNC, 0644);
    if (fd >= 0) close(fd);
    chmod(f, 0);
    fd = open(f, O_RDONLY);
    const int e1 = errno;
    CHECK(fd < 0 && e1 == EACCES, "app: open of its own mode 000 file: %s", fd < 0 ? strerror(e1) : "opened");
    if (fd >= 0) close(fd);
    mkdir(d, 0755);
    chmod(d, 0555);
    fd = open(g, O_CREAT | O_WRONLY, 0644);
    const int e2 = errno;
    CHECK(fd < 0 && e2 == EACCES, "app: new file in its own mode 555 directory: %s", fd < 0 ? strerror(e2) : "created");
    if (fd >= 0) close(fd);
    chmod(d, 0755);
    unlink(g);
    rmdir(d);
    chmod(f, 0644);
    unlink(f);
    return bad;
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (argc == 3 && strcmp(argv[1], "--app") == 0) return child(argv[2]);

    const int64_t caps = effective_caps();
    printf("the container holds %s (effective %#llx)\n",
           caps < 0 ? "?" : (caps & DAC_MASK) ? "the DAC capabilities: the app's copy must drop them"
                                              : "no DAC capabilities (rootless or setuid Darling): nothing to drop",
           (long long)caps);

    char self[1024];
    uint32_t sz = sizeof(self);
    if (_NSGetExecutablePath(self, &sz) != 0) { printf("BAD no executable path\n"); return 1; }
    const char *tmp = getenv("TMPDIR");
    char dir[1024], copy[1100];
    snprintf(dir, sizeof(dir), "%s/daccaps-%d/Containers/Bundle/Application/0D5B6E7A-0000-4000-8000-000000000297",
             tmp && *tmp ? tmp : "/tmp", getpid());
    char mk[1100];
    snprintf(mk, sizeof(mk), "%s", dir);
    for (char *p = mk + 1; *p; p++)
        if (*p == '/') { *p = 0; mkdir(mk, 0755); *p = '/'; }
    mkdir(mk, 0755);
    snprintf(copy, sizeof(copy), "%s/daccaps", dir);
    FILE *in = fopen(self, "rb"), *out = fopen(copy, "wb");
    if (!in || !out) { printf("BAD copy to %s: %s\n", copy, strerror(errno)); return 1; }
    char buf[65536];
    size_t n;
    while ((n = fread(buf, 1, sizeof(buf), in)) > 0) fwrite(buf, 1, n, out);
    fclose(in);
    fclose(out);
    chmod(copy, 0755);

    char *args[] = {copy, "--app", dir, NULL};
    pid_t pid;
    int st = 0, r = posix_spawn(&pid, copy, NULL, NULL, args, environ);
    if (r == 0) waitpid(pid, &st, 0);
    CHECK(r == 0 && WIFEXITED(st), "the app's copy ran: spawn %d, status %#x", r, st);
    if (r == 0 && WIFEXITED(st)) bad += WEXITSTATUS(st);
    unlink(copy);
    printf("daccaps: %s\n", bad ? "BAD" : "ok");
    return bad;
}
