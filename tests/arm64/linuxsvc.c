// tests/arm64/linuxsvc.c (arm64sim): a Linux system call made from a simulator program's own code with "svc #imm",
// imm other than 0x80, as x86Sim's guest shims make theirs (host/simfb, simshim, openurl, fseventsd: "svc #0xffe9";
// host/bluetoothsim: "svc #0xfffe"; x8 = the arm64 Linux number). An arm64 Linux kernel runs the instruction as it
// is, and libarm64jit maps the number on x86-64. Natively, mldr's seccomp filter turns every svc in the simulator's
// code range into SIGSYS, so that a Darwin "svc #0x80" gets XNU's answer (x86sim#264), and Darling's handler makes
// the Linux call. It must make it as the caller would have: the result in x0, every other register kept, and with
// the caller's signal mask. Inside the SIGSYS handler every signal is blocked, so a call that blocks (openurl's and
// fseventsd's inotify reads) waited with signals shut out, and nothing could interrupt or suspend that thread.
// Checks: getpid / gettid; registers other than x0 survive; rt_sigprocmask sees the caller's mask (a signal it
// blocked is blocked, one it didn't is not); a blocking read is interrupted by a signal (EINTR) and its handler runs;
// an error is -errno; "svc #0xfffe" does the same.
// Prints one line per check; "BAD" lines are differences. Exit status: the number of BAD lines.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: x86sim --phone NAME spawn
// tests/arm64/linuxsvc.sim (tests/arm64/native.sh runs every probe).
#include <errno.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/time.h>
#include <unistd.h>

// arm64 Linux system call numbers (asm-generic)
enum { L_CLOSE = 57, L_PIPE2 = 59, L_READ = 63, L_WRITE = 64, L_RT_SIGPROCMASK = 135, L_GETPID = 172, L_GETTID = 178 };
// Linux signal numbers (not Darwin's)
enum { L_SIGUSR1 = 10, L_SIGUSR2 = 12, L_SIGALRM = 14 };

static long lsvc(long n, long a, long b, long c, long d) {
    register long x0 __asm__("x0") = a, x1 __asm__("x1") = b, x2 __asm__("x2") = c, x3 __asm__("x3") = d;
    register long x8 __asm__("x8") = n;
    __asm__ volatile("svc #0xffe9" : "+r"(x0) : "r"(x1), "r"(x2), "r"(x3), "r"(x8) : "memory");
    return x0;
}
static long lsvc_fffe(long n, long a) {
    register long x0 __asm__("x0") = a;
    register long x8 __asm__("x8") = n;
    __asm__ volatile("svc #0xfffe" : "+r"(x0) : "r"(x8) : "memory");
    return x0;
}

static int bad;
#define CHECK(c, ...)                         \
    do {                                      \
        if (c) printf("ok  ");                \
        else { printf("BAD "); bad++; }       \
        printf(__VA_ARGS__);                  \
        printf("\n");                         \
    } while (0)

static volatile sig_atomic_t alarmed;
static void on_alarm(int s) { (void)s; alarmed = 1; }

static int wake_fd = -1;
static void *watchdog(void *arg) {
    (void)arg;
    sigset_t all;
    sigfillset(&all);
    pthread_sigmask(SIG_BLOCK, &all, NULL);  // SIGALRM is for the main thread
    sleep(3);
    if (write(wake_fd, "w", 1) != 1) perror("watchdog write");  // a read that wasn't interrupted ends here
    return NULL;
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);

    long pid = lsvc(L_GETPID, 0, 0, 0, 0), tid = lsvc(L_GETTID, 0, 0, 0, 0);
    CHECK(pid > 0 && pid == getpid(), "getpid: %ld (getpid() %d)", pid, getpid());
    CHECK(tid > 0, "gettid: %ld", tid);

    {  // every register but x0 kept, as the kernel's own svc keeps them
        uint64_t out[6];
        __asm__ volatile(
            "mov x8, #172\n"
            "movz x1, #0x1111\n movz x2, #0x2222\n movz x9, #0x9999\n movz x10, #0xaaaa\n"
            "movz x16, #0x1616\n movz x17, #0x1717\n"
            "svc #0xffe9\n"
            "stp x1, x2, [%0]\n stp x9, x10, [%0, #16]\n stp x16, x17, [%0, #32]\n"
            :
            : "r"(out)
            : "x0", "x1", "x2", "x8", "x9", "x10", "x16", "x17", "memory");
        CHECK(out[0] == 0x1111 && out[1] == 0x2222 && out[2] == 0x9999 && out[3] == 0xaaaa && out[4] == 0x1616 &&
                  out[5] == 0x1717,
              "registers kept: x1 %#llx x2 %#llx x9 %#llx x10 %#llx x16 %#llx x17 %#llx", (unsigned long long)out[0],
              (unsigned long long)out[1], (unsigned long long)out[2], (unsigned long long)out[3],
              (unsigned long long)out[4], (unsigned long long)out[5]);
    }

    {  // the caller's mask: SIGUSR1 blocked, SIGUSR2 and SIGALRM not
        sigset_t s;
        sigemptyset(&s);
        sigaddset(&s, SIGUSR1);
        pthread_sigmask(SIG_BLOCK, &s, NULL);
        uint64_t m = 0;
        long r = lsvc(L_RT_SIGPROCMASK, 0 /* SIG_BLOCK */, 0, (long)&m, 8);
        const int usr1 = (m >> (L_SIGUSR1 - 1)) & 1, usr2 = (m >> (L_SIGUSR2 - 1)) & 1, alrm = (m >> (L_SIGALRM - 1)) & 1;
        CHECK(r == 0 && usr1 && !usr2 && !alrm, "rt_sigprocmask: %ld, mask %#llx (SIGUSR1 %d, SIGUSR2 %d, SIGALRM %d: want 1 0 0)",
              r, (unsigned long long)m, usr1, usr2, alrm);
        pthread_sigmask(SIG_UNBLOCK, &s, NULL);
    }

    {  // a blocking read is interrupted by a signal the caller doesn't block
        int fds[2] = {-1, -1};
        long r = lsvc(L_PIPE2, (long)fds, 0, 0, 0);
        CHECK(r == 0 && fds[0] >= 0 && fds[1] >= 0, "pipe2: %ld (%d %d)", r, fds[0], fds[1]);
        if (r == 0) {
            wake_fd = fds[1];
            struct sigaction sa;
            memset(&sa, 0, sizeof(sa));
            sa.sa_handler = on_alarm;  // no SA_RESTART: the read returns EINTR
            sigaction(SIGALRM, &sa, NULL);
            pthread_t w;
            pthread_create(&w, NULL, watchdog, NULL);
            struct itimerval it = {{0, 0}, {0, 200 * 1000}};
            setitimer(ITIMER_REAL, &it, NULL);
            char c;
            long n = lsvc(L_READ, fds[0], (long)&c, 1, 0);
            CHECK(n == -EINTR && alarmed, "blocking read: %ld (want %d, -EINTR), handler ran: %d", n, -EINTR, (int)alarmed);
            pthread_join(w, NULL);
            lsvc(L_CLOSE, fds[0], 0, 0, 0);
            lsvc(L_CLOSE, fds[1], 0, 0, 0);
        }
    }

    long e = lsvc(L_READ, -1, 0, 0, 0);
    CHECK(e == -EBADF, "error: read(-1) %ld (want %d, -EBADF)", e, -EBADF);
    long p2 = lsvc_fffe(L_GETPID, 0);
    CHECK(p2 == pid, "svc #0xfffe getpid: %ld", p2);

    printf("linuxsvc: %s\n", bad ? "BAD" : "ok");
    return bad;
}
